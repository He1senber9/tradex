//! 任务创建、状态推进、审批与失败重试逻辑。

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use crate::{
    config::{ConfigBundle, TEAM_DIR},
    gates, git,
    state::{
        ApprovalRecord, HistoryEvent, TaskState, TaskStore, ensure_events_file, now_string,
        validate_task_id,
    },
};

/// 创建新任务的参数。
pub struct CreateTaskOptions<'a> {
    /// 任务类型，对应 branch_prefixes 的键。
    pub task_type: &'a str,
    /// 任务标题。
    pub title: &'a str,
    /// 可选显式任务 ID；未提供时由类型和标题生成。
    pub id: Option<&'a str>,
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
    let prefix = config.branch_prefix(options.task_type)?;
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
    // 所有预检必须在任何目录/分支/worktree 写入之前完成。
    let start_point = git::resolve_branch_start_point(repo_root, &base_branch)?;
    if git::branch_exists(repo_root, &branch)? {
        bail!("分支已存在: {branch}");
    }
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
        // 尽力清理 worktree add 自身失败后可能遗留的半成品，不覆盖原始错误。
        let _ = git::run_git(repo_root, &["worktree", "remove", "--force", &worktree_str]);
        let _ = git::run_git(repo_root, &["branch", "-D", &branch]);
        let _ = fs::remove_dir_all(&worktree_path);
        return Err(error).with_context(|| format!("创建任务 worktree 失败: {worktree_path:?}"));
    }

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
    let attempts = state.attempts.get(&current).copied().unwrap_or(0);
    if attempts >= max_attempts {
        bail!(
            "状态 {current} 已达到最大重试次数 {max_attempts}，需要人工介入（task advance 或人工修复）"
        );
    }
    let next_attempt = attempts + 1;
    state.attempts.insert(current.clone(), next_attempt);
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

#[cfg(test)]
mod tests {
    use super::slugify;

    #[test]
    fn slugifies_ascii_titles_and_falls_back_for_non_ascii() {
        assert_eq!(slugify("Add Profit Weekly View!"), "add-profit-weekly-view");
        let generated = slugify("收益曲线按周聚合");
        assert!(generated.starts_with("task-"));
    }
}
