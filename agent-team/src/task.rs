//! 任务创建、状态推进、审批与失败重试逻辑。

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use crate::{
    branch,
    config::{ConfigBundle, TEAM_DIR},
    gates, git,
    state::{
        ApprovalRecord, HistoryEvent, TaskState, TaskStore, ensure_events_file, now_string,
        validate_task_id,
    },
};

/// 创建新任务的参数。
pub struct CreateTaskOptions<'a> {
    /// 任务类型，对应 branch_prefixes 的键，或保留类型 `release`/`hotfix`。
    pub task_type: &'a str,
    /// 任务标题。
    pub title: &'a str,
    /// 可选显式任务 ID；未提供时由类型和标题生成。
    pub id: Option<&'a str>,
    /// 可选显式分支：仅发布/热修任务使用，格式 `release/x.y.z` 或 `hotfix/x.y.z`。
    pub branch: Option<&'a str>,
    /// 可选基线分支。
    pub base: Option<&'a str>,
    /// 可选 worktree 路径覆盖。
    pub worktree: Option<&'a Path>,
}

/// 创建任务分支、worktree、任务目录与初始状态。
pub fn create_task(
    repo_root: &Path,
    config: &ConfigBundle,
    options: CreateTaskOptions<'_>,
) -> Result<(TaskState, TaskStore)> {
    let title = options.title.trim();
    if title.is_empty() {
        bail!("任务标题不能为空");
    }
    // 串行化任务创建，避免预检与写入之间的并发分支/worktree 竞态。
    let _create_lock = acquire_create_lock(repo_root)?;
    let task_id = match options.id {
        Some(id) => {
            validate_task_id(id)?;
            id.to_owned()
        }
        None => format!("{}-{}", options.task_type, slugify(title)),
    };
    validate_task_id(&task_id)?;
    if repo_root.join("docs").join("tasks").join(&task_id).exists() {
        bail!("任务目录已存在: docs/tasks/{task_id}");
    }
    let is_release = options.task_type == "release";
    let is_hotfix = options.task_type == "hotfix";
    let (branch, base_branch) = if is_release || is_hotfix {
        let prefix = if is_release {
            &config.team.branch_policy.release_prefix
        } else {
            &config.team.branch_policy.hotfix_prefix
        };
        let branch = options
            .branch
            .with_context(|| {
                format!(
                    "{} 任务必须通过 --branch 指定 `{prefix}x.y.z` 分支",
                    options.task_type
                )
            })?
            .trim();
        branch::parse_version_branch(branch, prefix)?;
        let required_base = if is_release {
            &config.team.branch_policy.integration
        } else {
            &config.team.branch_policy.production
        };
        if let Some(base) = options.base
            && base != required_base
        {
            bail!(
                "{} 任务基线必须为 `{required_base}`，当前: `{base}`",
                options.task_type
            );
        }
        (branch.to_owned(), required_base.clone())
    } else {
        if options.branch.is_some() {
            bail!("仅 release/hotfix 任务支持 --branch；普通任务分支由 --type 前缀与标题生成");
        }
        let prefix = config.branch_prefix(options.task_type)?;
        let type_prefix = format!("{}-", options.task_type);
        let slug = task_id
            .strip_prefix(&type_prefix)
            .filter(|value| !value.is_empty())
            .unwrap_or(&task_id)
            .to_owned();
        let branch = format!("{prefix}{slug}");
        let base_branch = options
            .base
            .unwrap_or(&config.team.default_branch)
            .to_owned();
        // 基线必须属于合法分支类别，且普通任务只能基于集成分支创建。
        match branch::classify_branch(&base_branch, &config.team) {
            Ok(branch::BranchKind::Integration) => {}
            Ok(branch::BranchKind::Production) => {
                bail!(
                    "生产分支 `{}` 不能作为新任务基线；请使用 `{}`",
                    base_branch,
                    config.team.default_branch
                );
            }
            Ok(_) => {
                bail!(
                    "普通任务只能基于集成分支 `{}` 创建，当前基线: `{}`",
                    config.team.branch_policy.integration,
                    base_branch
                );
            }
            Err(classify_error) => {
                // 未知名称若不存在，保留“基线分支不存在”的既有错误语义。
                let _ = git::resolve_branch_start_point(repo_root, &base_branch)?;
                return Err(classify_error);
            }
        }
        (branch, base_branch)
    };
    // 所有预检必须在任何目录/分支/worktree 写入之前完成。
    let start_point = git::resolve_branch_start_point(repo_root, &base_branch)?;
    if git::branch_exists(repo_root, &branch)? {
        bail!("分支已存在: {branch}");
    }
    let type_prefix = format!("{}-", options.task_type);
    let slug = task_id
        .strip_prefix(&type_prefix)
        .filter(|value| !value.is_empty())
        .unwrap_or(&task_id)
        .to_owned();
    let worktree_path: PathBuf = match options.worktree {
        Some(path) if path.is_absolute() => path.to_path_buf(),
        Some(path) => repo_root.join(path),
        None => git::default_worktree_root(repo_root)?.join(&slug),
    };
    if worktree_path.exists() {
        bail!("worktree 路径已存在: {}", worktree_path.display());
    }
    if let Some(parent) = worktree_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("创建 worktree 父目录失败: {}", parent.display()))?;
    }
    let worktree_str = worktree_path.to_string_lossy().into_owned();
    if let Err(error) = git::run_git(
        repo_root,
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            &branch,
            &worktree_str,
            &start_point,
        ],
    ) {
        cleanup_created_worktree(repo_root, &worktree_path, &branch);
        return Err(error).with_context(|| format!("创建任务 worktree 失败: {worktree_path:?}"));
    }

    let setup = (|| -> Result<(TaskState, TaskStore)> {
        let base_commit = git::current_head(&worktree_path)?;
        let store = TaskStore::new(&worktree_path, &task_id)?;
        fs::create_dir_all(store.task_dir.join("logs"))?;
        fs::create_dir_all(store.task_dir.join("handoffs"))?;
        ensure_events_file(&store)?;

        let now = now_string();
        let initial_state = config.initial_state()?;
        let state = TaskState {
            task_id: task_id.clone(),
            task_type: options.task_type.to_owned(),
            title: title.to_owned(),
            phase: "intake".to_owned(),
            branch: branch.clone(),
            worktree: worktree_str.clone(),
            base_branch: base_branch.clone(),
            base_commit,
            created_at: now.clone(),
            updated_at: now.clone(),
            attempts: BTreeMap::new(),
            approvals: BTreeMap::new(),
            gates: BTreeMap::new(),
            github: Default::default(),
            history: vec![HistoryEvent {
                at: now,
                from: "new".to_owned(),
                to: "intake".to_owned(),
                actor: "teamctl".to_owned(),
                reason: Some(format!("创建任务，初始负责人: {}", initial_state.owner)),
            }],
        };

        let template_path = repo_root.join(TEAM_DIR).join("templates").join("brief.md");
        let template = fs::read_to_string(&template_path)
            .with_context(|| format!("读取任务模板失败: {}", template_path.display()))?;
        let brief = template
            .replace("{{TITLE}}", title)
            .replace("{{TASK_ID}}", &task_id)
            .replace("{{TASK_TYPE}}", options.task_type)
            .replace("{{BRANCH}}", &branch)
            .replace("{{CREATED_AT}}", &state.created_at);
        fs::write(store.task_dir.join("brief.md"), brief)
            .with_context(|| format!("写入任务说明失败: {}", store.task_dir.display()))?;
        store.save(&state)?;
        store.append_event(&store.state_event(
            "task_created",
            "teamctl",
            serde_json::json!({
                "type": options.task_type,
                "title": title,
                "branch": branch,
                "worktree": worktree_str,
                "baseBranch": base_branch,
            }),
        ))?;
        Ok((state, store))
    })();
    match setup {
        Ok(result) => Ok(result),
        Err(error) => {
            cleanup_created_worktree(repo_root, &worktree_path, &branch);
            Err(error)
        }
    }
}

fn acquire_create_lock(repo_root: &Path) -> Result<File> {
    let lock_path = git::common_git_dir(repo_root)?.join("teamctl-task-create.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .with_context(|| format!("打开任务创建锁失败: {}", lock_path.display()))?;
    file.lock()
        .with_context(|| format!("获取任务创建锁失败: {}", lock_path.display()))?;
    Ok(file)
}

/// 尽力清理本次任务创建产生的 worktree、分支与目录，不覆盖原始错误。
fn cleanup_created_worktree(repo_root: &Path, worktree_path: &Path, branch: &str) {
    let worktree_str = worktree_path.to_string_lossy().into_owned();
    let _ = git::run_git(repo_root, &["worktree", "remove", "--force", &worktree_str]);
    let _ = git::run_git(repo_root, &["branch", "-D", branch]);
    let _ = fs::remove_dir_all(worktree_path);
}

/// 校验当前状态要求并推进到下一状态。
pub fn advance_task(
    store: &TaskStore,
    config: &ConfigBundle,
    target_override: Option<&str>,
) -> Result<TaskState> {
    let mut state = store.load()?;
    let current = state.phase.clone();
    let state_config = config
        .team
        .states
        .get(&current)
        .with_context(|| format!("未知状态: {current}"))?;
    if state_config.terminal {
        bail!("任务已处于终止状态 {current}");
    }
    let expected = state_config
        .next
        .as_deref()
        .with_context(|| format!("状态 {current} 未配置 next"))?;
    if let Some(target) = target_override
        && target != expected
    {
        bail!("状态 {current} 只允许推进到 {expected}，而不是 {target}");
    }
    let target = expected.to_owned();
    if !config.team.states.contains_key(&target) {
        bail!("目标状态不存在: {target}");
    }
    let mut errors = Vec::new();
    for artifact in &state_config.required_artifacts {
        let path = store.artifact_path(artifact)?;
        if !path.is_file() {
            errors.push(format!("缺少必需产物: {artifact}"));
        }
    }
    if let Some(approval) = &state_config.approval
        && !state.approvals.contains_key(approval)
    {
        errors.push(format!(
            "缺少人工审批: {approval}（执行 teamctl task approve {} --gate {approval} --by <name>）",
            state.task_id
        ));
    }
    if current == "intake" {
        let brief_path = store.artifact_path("brief.md")?;
        if brief_path.is_file() {
            let check = crate::requirement::check_brief_file(&brief_path)?;
            if !check.valid {
                errors.extend(
                    check
                        .issues
                        .into_iter()
                        .map(|issue| format!("需求文档不规范: {issue}")),
                );
            }
        }
    }
    if current == "product_review" {
        let report_path = store.artifact_path("product-review.md")?;
        if report_path.is_file() {
            let report = fs::read_to_string(&report_path)
                .with_context(|| format!("读取产品审核报告失败: {}", report_path.display()))?;
            match product_review_conclusion(&report) {
                Some(conclusion)
                    if conclusion.starts_with("通过") && !conclusion.contains("需修改") => {}
                Some(conclusion) if conclusion.contains("需修改") => errors.push(format!(
                    "product-review.md 结论为“需修改”，请执行 teamctl task retry {} 退回 implementing 修复",
                    state.task_id
                )),
                Some(conclusion) => errors.push(format!(
                    "product-review.md 结论必须为“通过”才能进入 review，当前结论: {conclusion}"
                )),
                None => errors.push(
                    "product-review.md 缺少明确的“结论：通过 / 需修改”行".to_owned(),
                ),
            }
            errors.extend(crate::ui::verify_product_review_evidence(
                store, &state, &report,
            )?);
        }
    }
    let worktree = git::resolve_worktree(&store.repo_root, &state.worktree);
    errors.extend(gates::verify_state_gates(
        &state,
        state_config,
        config,
        &worktree,
    )?);
    if !errors.is_empty() {
        bail!("无法推进 {current} -> {target}:\n- {}", errors.join("\n- "));
    }
    let now = now_string();
    state.phase = target.clone();
    state.updated_at = now.clone();
    state.history.push(HistoryEvent {
        at: now,
        from: current.clone(),
        to: target.clone(),
        actor: "teamctl".to_owned(),
        reason: None,
    });
    store.save(&state)?;
    store.append_event(&store.state_event(
        "state_transition",
        "teamctl",
        serde_json::json!({ "from": current, "to": target }),
    ))?;
    Ok(state)
}

/// 将当前阶段退回 on_failure 状态，最多允许配置的 max_attempts 次。
pub fn retry_task(
    store: &TaskStore,
    config: &ConfigBundle,
    reason: Option<&str>,
) -> Result<TaskState> {
    let mut state = store.load()?;
    let current = state.phase.clone();
    let state_config = config
        .team
        .states
        .get(&current)
        .with_context(|| format!("未知状态: {current}"))?;
    let target = state_config.on_failure.clone().with_context(|| {
        format!("状态 {current} 不支持自动退回；请人工检查后通过 task advance 处理")
    })?;
    let max_attempts = state_config.max_attempts.unwrap_or(3);
    let attempt_key = attempt_key(&current);
    let attempts = state.attempts.get(&attempt_key).copied().unwrap_or(0);
    if attempts >= max_attempts {
        bail!(
            "状态 {current} 已达到最大重试次数 {max_attempts}，需要人工介入（task advance 或人工修复）"
        );
    }
    let next_attempt = attempts + 1;
    state.attempts.insert(attempt_key, next_attempt);
    let now = now_string();
    state.phase = target.clone();
    state.updated_at = now.clone();
    state.history.push(HistoryEvent {
        at: now,
        from: current.clone(),
        to: target.clone(),
        actor: "teamctl".to_owned(),
        reason: reason.map(str::to_owned),
    });
    store.save(&state)?;
    store.append_event(&store.state_event(
        "state_retry",
        "teamctl",
        serde_json::json!({
            "from": current,
            "to": target,
            "attempt": next_attempt,
            "maxAttempts": max_attempts,
            "reason": reason,
        }),
    ))?;
    Ok(state)
}

/// 记录人工审批。
pub fn approve_task(
    store: &TaskStore,
    config: &ConfigBundle,
    gate: &str,
    by: &str,
    note: Option<&str>,
) -> Result<TaskState> {
    if gate.trim().is_empty() || by.trim().is_empty() {
        bail!("审批名称和审批人不能为空");
    }
    let known = config
        .team
        .states
        .values()
        .any(|state| state.approval.as_deref() == Some(gate));
    if !known {
        bail!("未知审批门禁: {gate}");
    }
    let mut state = store.load()?;
    let now = now_string();
    state.approvals.insert(
        gate.to_owned(),
        ApprovalRecord {
            by: by.trim().to_owned(),
            approved_at: now.clone(),
            note: note.map(str::to_owned),
        },
    );
    state.updated_at = now;
    store.save(&state)?;
    store.append_event(&store.state_event(
        "approval",
        by,
        serde_json::json!({ "gate": gate, "note": note }),
    ))?;
    Ok(state)
}

/// 将标题转成稳定 URL/分支友好的 slug。
pub fn slugify(title: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        format!("task-{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
    } else {
        trimmed.chars().take(48).collect::<String>()
    }
}

/// 解析 `product-review.md` 中 `结论：通过 / 需修改` 行的值。
fn product_review_conclusion(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        let stripped = trimmed.trim_start_matches(['-', '*', '+', '#', ' ']).trim();
        let normalized = stripped.replace("**", "").replace('`', "");
        let Some(rest) = normalized.trim().strip_prefix("结论") else {
            continue;
        };
        let Some(value) = rest
            .trim_start()
            .strip_prefix('：')
            .or_else(|| rest.trim_start().strip_prefix(':'))
        else {
            continue;
        };
        let value = value.trim();
        if !value.is_empty() {
            return Some(value.to_owned());
        }
    }
    None
}

/// 将 snake_case 状态名转换为 lowerCamelCase 尝试计数键；
/// 单段状态名（如 `qa`、`review`）保持原样以兼容既有状态文件。
fn attempt_key(state: &str) -> String {
    let mut key = String::with_capacity(state.len());
    let mut uppercase_next = false;
    for ch in state.chars() {
        if ch == '_' {
            uppercase_next = true;
            continue;
        }
        if uppercase_next {
            key.extend(ch.to_uppercase());
            uppercase_next = false;
        } else {
            key.push(ch);
        }
    }
    key
}

#[cfg(test)]
mod tests {
    use super::{attempt_key, product_review_conclusion, slugify};

    #[test]
    fn attempt_keys_convert_snake_case_to_lower_camel_case() {
        assert_eq!(attempt_key("qa"), "qa");
        assert_eq!(attempt_key("review"), "review");
        assert_eq!(attempt_key("product_review"), "productReview");
        assert_eq!(attempt_key("ready_for_release"), "readyForRelease");
    }

    #[test]
    fn parses_product_review_conclusion_line() {
        assert_eq!(
            product_review_conclusion("# 产品审核报告\n\n- 结论：**通过**\n").as_deref(),
            Some("通过")
        );
        assert_eq!(
            product_review_conclusion("结论: 需修改\n").as_deref(),
            Some("需修改")
        );
        assert_eq!(
            product_review_conclusion("- 结论：通过 / 需修改\n").as_deref(),
            Some("通过 / 需修改")
        );
        assert_eq!(product_review_conclusion("# 产品审核报告\n"), None);
    }

    #[test]
    fn slugifies_ascii_titles_and_falls_back_for_non_ascii() {
        assert_eq!(slugify("Add Profit Weekly View!"), "add-profit-weekly-view");
        let generated = slugify("收益曲线按周聚合");
        assert!(generated.starts_with("task-"));
    }
}
