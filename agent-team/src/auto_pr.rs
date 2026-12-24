//! PR 自动维护：评审 -> 按负责 Agent 在现有分支修复 -> 推送 -> 复评 -> 自动合并。

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use crate::{
    branch::{self, PrFlow},
    config::ConfigBundle,
    git,
    github::GhClient,
    process::{format_command, run_logged_process},
    review::{self, ReviewFinding},
};

/// 自动 PR 维护运行参数。
#[derive(Debug, Clone)]
pub struct AutoPrOptions {
    /// 评审与开发使用的工具适配器名称。
    pub tool: String,
    /// 可选指定 Reviewer Agent（ID 或名称）。
    pub reviewer_agent: Option<String>,
    /// 可选覆盖最大评审-修复轮次。
    pub max_rounds: Option<u32>,
    /// 是否允许在检查通过后合并 PR。
    pub allow_merge: bool,
}

/// 单个 PR 自动维护结果。
#[derive(Debug, Clone)]
pub struct AutoPrOutcome {
    /// PR 编号。
    pub pr_number: u64,
    /// merged / waiting_checks / clean / skipped / head_changed。
    pub status: String,
    /// 结果说明。
    pub message: String,
    /// 实际执行的评审轮次。
    pub rounds: u32,
}

/// 对单个 PR 执行一轮或多轮自动评审、修复和合并。
pub fn run_auto_pr(
    repo_root: &Path,
    config: &ConfigBundle,
    pr_number: u64,
    options: &AutoPrOptions,
) -> Result<AutoPrOutcome> {
    let client = GhClient::from_env();
    let meta_raw = client.pr_view(repo_root, pr_number)?;
    let meta: serde_json::Value = serde_json::from_str(&meta_raw).context("解析 PR 元数据失败")?;
    let branch = meta
        .get("headRefName")
        .and_then(|value| value.as_str())
        .context("PR 缺少 headRefName")?
        .to_owned();
    let base = meta
        .get("baseRefName")
        .and_then(|value| value.as_str())
        .context("PR 缺少 baseRefName")?
        .to_owned();
    // 流向校验先于 Draft/冲突/状态跳过，确保非法流向始终返回明确错误。
    let flow = branch::validate_pr_flow(&branch, &base, &config.team)?;
    let state = meta
        .get("state")
        .and_then(|value| value.as_str())
        .unwrap_or("OPEN");
    if state != "OPEN" {
        return Ok(AutoPrOutcome {
            pr_number,
            status: "skipped".to_owned(),
            message: format!("PR 状态为 {state}，跳过"),
            rounds: 0,
        });
    }
    if meta.get("isDraft").and_then(|value| value.as_bool()) == Some(true) {
        return Ok(AutoPrOutcome {
            pr_number,
            status: "skipped".to_owned(),
            message: "PR 是 Draft，跳过".to_owned(),
            rounds: 0,
        });
    }
    if meta.get("mergeable").and_then(|value| value.as_str()) == Some("CONFLICTING") {
        return Ok(AutoPrOutcome {
            pr_number,
            status: "skipped".to_owned(),
            message: "PR 存在合并冲突，需要人工处理".to_owned(),
            rounds: 0,
        });
    }
    match flow {
        PrFlow::AutoMerge => {}
        PrFlow::ManualRelease => {
            return Ok(AutoPrOutcome {
                pr_number,
                status: "skipped".to_owned(),
                message: format!(
                    "PR 目标为生产分支 `{base}`（`{branch}` -> `{base}`），需要人工发布评审与检查单核对，跳过自动合并"
                ),
                rounds: 0,
            });
        }
        PrFlow::BackMerge => {
            return Ok(AutoPrOutcome {
                pr_number,
                status: "skipped".to_owned(),
                message: format!(
                    "PR 为回合并流向（`{branch}` -> `{base}`），需要人工按检查单处理，跳过自动合并"
                ),
                rounds: 0,
            });
        }
    }
    let worktree = git::worktree_for_branch(repo_root, &branch)?.with_context(|| {
        format!("未找到 PR 分支 `{branch}` 的本地 worktree；请在已有该分支或先 checkout 后重试")
    })?;
    if git::current_branch(&worktree)? != branch {
        bail!(
            "worktree {} 当前分支与 PR 分支 `{branch}` 不一致",
            worktree.display()
        );
    }
    if !git::is_clean(&worktree)? {
        bail!("PR 分支 `{branch}` 的 worktree 存在未提交变更，请先清理后自动处理");
    }
    let max_rounds = options
        .max_rounds
        .unwrap_or(config.team.auto_merge.max_rounds);
    if max_rounds == 0 {
        bail!("最大评审修复轮次必须大于 0");
    }
    let mut last_artifact_dir: Option<PathBuf> = None;
    for round in 1..=max_rounds {
        let outcome = review::run_pr_review(
            repo_root,
            config,
            pr_number,
            &options.tool,
            options.reviewer_agent.as_deref(),
            None,
            round == 1,
        )?;
        let findings = review::load_findings(&outcome.artifact_dir.join("review-findings.json"))?;
        last_artifact_dir = Some(outcome.artifact_dir.clone());
        if findings.is_empty() {
            if !options.allow_merge {
                return Ok(AutoPrOutcome {
                    pr_number,
                    status: "clean".to_owned(),
                    message: "评审无问题；自动合并已禁用".to_owned(),
                    rounds: round,
                });
            }
            let reviewed_head = outcome
                .reviewed_head
                .clone()
                .or_else(|| {
                    meta.get("headRefOid")
                        .and_then(|value| value.as_str())
                        .map(str::to_owned)
                })
                .context("缺少已评审的 PR head SHA")?;
            let current_meta_raw = client.pr_view(repo_root, pr_number)?;
            let current_meta: serde_json::Value =
                serde_json::from_str(&current_meta_raw).context("解析合并前 PR 元数据失败")?;
            let current_branch = current_meta
                .get("headRefName")
                .and_then(|value| value.as_str())
                .context("合并前 PR 元数据缺少 headRefName")?;
            let current_base = current_meta
                .get("baseRefName")
                .and_then(|value| value.as_str())
                .context("合并前 PR 元数据缺少 baseRefName")?;
            let current_flow =
                branch::validate_pr_flow(current_branch, current_base, &config.team)?;
            if current_branch != branch || current_base != base || current_flow != PrFlow::AutoMerge
            {
                return Ok(AutoPrOutcome {
                    pr_number,
                    status: "skipped".to_owned(),
                    message: format!(
                        "评审后 PR 流向已变化（已校验 `{branch}` -> `{base}`，当前 `{current_branch}` -> `{current_base}`），跳过自动合并，需重新评审并人工处理"
                    ),
                    rounds: round,
                });
            }
            let current_head = current_meta
                .get("headRefOid")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            if current_head != reviewed_head {
                return Ok(AutoPrOutcome {
                    pr_number,
                    status: "head_changed".to_owned(),
                    message: format!(
                        "评审后 PR head 已变化（已评审 `{reviewed_head}` -> 当前 `{current_head}`），等待下一轮重新评审"
                    ),
                    rounds: round,
                });
            }
            let checks = client.pr_checks(repo_root, pr_number)?;
            if !checks.is_ready() {
                let status = if checks.failed > 0 {
                    "checks_failed"
                } else {
                    "waiting_checks"
                };
                return Ok(AutoPrOutcome {
                    pr_number,
                    status: status.to_owned(),
                    message: format!(
                        "评审通过但 CI 未通过/未完成: passed={}, pending={}, failed={} ({})",
                        checks.passed, checks.pending, checks.failed, checks.detail
                    ),
                    rounds: round,
                });
            }
            let reviewer_id = config
                .agents
                .first_by_role("reviewer")
                .map(|agent| agent.id.as_str())
                .unwrap_or("reviewer");
            let resolved =
                review::resolve_bot_review_threads(&client, repo_root, pr_number, reviewer_id)?;
            if resolved > 0 {
                eprintln!("[auto-pr] 已解决 {resolved} 个 Agent 评审线程");
            }
            let merge_output = client.merge_pr(
                repo_root,
                pr_number,
                Some(&reviewed_head),
                &config.team.auto_merge.merge_method,
                config.team.auto_merge.delete_branch,
            )?;
            let summary = if merge_output.is_empty() {
                "已合并".to_owned()
            } else {
                merge_output
            };
            return Ok(AutoPrOutcome {
                pr_number,
                status: "merged".to_owned(),
                message: summary,
                rounds: round,
            });
        }
        if round == max_rounds {
            bail!(
                "PR #{pr_number} 在 {max_rounds} 轮自动修复后仍有 {} 个评审问题，需要人工处理",
                findings.len()
            );
        }
        let head_before = git::current_head(&worktree)?;
        let groups = group_findings(config, &findings)?;
        for (agent_id, agent_findings) in &groups {
            let agent = config
                .agents
                .by_id(agent_id)
                .with_context(|| format!("未找到负责 Agent: {agent_id}"))?;
            let prompt = build_developer_prompt(
                config,
                &meta,
                &branch,
                agent.name.as_str(),
                agent.id.as_str(),
                agent_findings,
                round,
            )?;
            let prompt_file = outcome
                .artifact_dir
                .join(format!("auto-fix-round-{round}-{agent_id}.prompt.md"));
            fs::write(&prompt_file, &prompt)?;
            let log_file = outcome
                .artifact_dir
                .join(format!("auto-fix-round-{round}-{agent_id}.log"));
            run_tool_prompt(
                config,
                &options.tool,
                &worktree,
                &prompt,
                "implementer",
                agent_id,
                &log_file,
            )?;
            eprintln!(
                "[auto-pr] PR #{pr_number} round {round}: {} ({}) 已执行修复（log={}）",
                agent.name,
                agent.id,
                log_file.display()
            );
        }
        let dirty = !git::is_clean(&worktree)?;
        let head_after = git::current_head(&worktree)?;
        if !dirty && head_after == head_before {
            bail!(
                "开发者 Agent 未产生任何代码变更（PR #{pr_number}, round {round}）；修复提示词位于 {}",
                outcome.artifact_dir.display()
            );
        }
        if dirty {
            git::run_git(&worktree, &["add", "-A"])?;
            let message = format!("fix: address PR #{pr_number} review findings (round {round})");
            git::run_git(&worktree, &["commit", "-m", &message])?;
        }
        git::run_git(&worktree, &["push", "origin", &branch])
            .with_context(|| format!("推送 PR 分支失败: {branch}"))?;
    }
    let _ = last_artifact_dir;
    bail!("PR #{pr_number} 自动处理循环异常结束")
}

fn group_findings<'a>(
    config: &ConfigBundle,
    findings: &'a [ReviewFinding],
) -> Result<BTreeMap<String, Vec<&'a ReviewFinding>>> {
    let mut groups: BTreeMap<String, Vec<&'a ReviewFinding>> = BTreeMap::new();
    for finding in findings {
        let agent = config
            .agents
            .route_for_file(finding.file.as_deref())
            .with_context(
                || "无法为评审问题路由负责 Agent，请检查 agents.yaml 的 areas/default_agent",
            )?;
        groups.entry(agent.id.clone()).or_default().push(finding);
    }
    Ok(groups)
}

fn build_developer_prompt(
    config: &ConfigBundle,
    meta: &serde_json::Value,
    branch: &str,
    agent_name: &str,
    agent_id: &str,
    findings: &[&ReviewFinding],
    round: u32,
) -> Result<String> {
    let role_path = config.repo_root.join("agent-team/roles/implementer.md");
    let role_text = fs::read_to_string(&role_path)
        .with_context(|| format!("读取 Implementer 角色失败: {}", role_path.display()))?;
    let title = meta
        .get("title")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let url = meta
        .get("url")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let findings_json = serde_json::to_string_pretty(findings)?;
    let mut prompt = String::new();
    prompt.push_str(role_text.trim());
    prompt.push_str("\n\n---\n\n# PR Auto-Fix Session\n\n");
    prompt.push_str(&format!(
        "- 开发者 Agent: {agent_name} (`{agent_id}`)\n- PR: [{title}]({url})\n- 当前 PR 分支: `{branch}`\n- 修复轮次: {round}\n\n\
## 环境与边界\n\
1. 已在 PR 原分支 `{branch}` 的 worktree 中运行，必须继续在此分支修复。\n\
2. 不创建新分支、不创建新 worktree、不 force push。\n\
3. 不要执行 `git commit` 或 `git push`，由 teamctl 统一提交并推送。\n\
4. 只修复下列评审发现的问题，并补充/更新必要测试，不扩大范围。\n\n\
## 待修复 Findings\n\n\
```json\n{findings_json}\n```\n\n\
完成后简要说明修改文件、测试命令和结果。\n"
    ));
    Ok(prompt)
}

#[allow(clippy::too_many_arguments)]
fn run_tool_prompt(
    config: &ConfigBundle,
    tool_name: &str,
    workdir: &Path,
    prompt: &str,
    role: &str,
    agent_id: &str,
    log_path: &Path,
) -> Result<()> {
    let tool = config
        .tools
        .get(tool_name)
        .with_context(|| format!("未找到工具适配器: {tool_name}"))?;
    let args = tool
        .args
        .iter()
        .map(|arg| {
            arg.replace("{prompt}", prompt)
                .replace("{role}", role)
                .replace("{agent_id}", agent_id)
                .replace("{task_id}", "")
        })
        .collect::<Vec<_>>();
    let result = run_logged_process(
        &tool.program,
        &args,
        workdir,
        &tool.env,
        tool.timeout_seconds,
        log_path,
    )
    .with_context(|| format!("启动工具 {tool_name} 失败"))?;
    if !result.success {
        bail!(
            "工具 {tool_name} 执行失败（exit={:?}, timeout={}）：{}",
            result.exit_code,
            result.timed_out,
            format_command(&tool.program, &args)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::group_findings;
    use crate::{config::ConfigBundle, review::ReviewFinding};
    use std::path::Path;

    #[test]
    fn routes_findings_to_named_developer_agents() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        let config = ConfigBundle::load(repo_root).expect("config");
        let findings = vec![
            ReviewFinding {
                severity: "P1".to_owned(),
                file: Some("trade-app/src/main.rs".to_owned()),
                line: Some(1),
                title: "desktop".to_owned(),
                body: "fix".to_owned(),
            },
            ReviewFinding {
                severity: "P1".to_owned(),
                file: Some("trade-web/src/lib.rs".to_owned()),
                line: Some(1),
                title: "web".to_owned(),
                body: "fix".to_owned(),
            },
        ];
        let groups = group_findings(&config, &findings).expect("route");
        assert_eq!(groups.get("implementer-desktop").map(Vec::len), Some(1));
        assert_eq!(groups.get("implementer").map(Vec::len), Some(1));
    }
}
