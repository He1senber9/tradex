//! PR 自动评审：调用 Reviewer Agent CLI、解析 findings、提交行内评论与创建可指派 Issue。

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::{
    config::ConfigBundle,
    github::GhClient,
    process::{format_command, run_logged_process},
    state::{TaskState, TaskStore},
};

/// 评审 Agent 输出的 findings 文档。
#[derive(Debug, Clone, Deserialize)]
struct ReviewDocument {
    #[serde(default)]
    summary: String,
    #[serde(default)]
    verdict: Option<String>,
    #[serde(default)]
    findings: Vec<ReviewFinding>,
}

/// 单条评审问题。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct ReviewFinding {
    pub(crate) severity: String,
    #[serde(default)]
    pub(crate) file: Option<String>,
    #[serde(default)]
    pub(crate) line: Option<u32>,
    pub(crate) title: String,
    pub(crate) body: String,
}

/// GitHub PR Review 提交载荷。
#[derive(Debug, Serialize)]
struct ReviewPayload {
    #[serde(skip_serializing_if = "Option::is_none")]
    commit_id: Option<String>,
    body: String,
    event: String,
    comments: Vec<ReviewComment>,
}

/// PR 行内评审评论。
#[derive(Debug, Clone, Serialize)]
struct ReviewComment {
    path: String,
    line: u32,
    side: &'static str,
    body: String,
}

/// 评审过程中创建的跟踪 Issue。
#[derive(Debug, Clone, Serialize)]
pub struct CreatedReviewIssue {
    /// Issue 编号。
    pub number: u64,
    /// Issue URL。
    pub url: String,
    /// 严重级别。
    pub severity: String,
    /// 负责 Agent ID。
    pub agent_id: String,
    /// 负责 Agent 名称。
    pub agent_name: String,
    /// 实际 GitHub 指派账号。
    pub assigned_to: Option<String>,
}

/// PR 评审结果摘要。
#[derive(Debug, Clone, Serialize)]
pub struct ReviewOutcome {
    /// 基于 findings 得到的评审结论事件。
    pub event: String,
    /// 实际提交给 GitHub 的评审事件（自建 PR 可能降级为 `COMMENT`）。
    pub github_event: String,
    /// 评审摘要。
    pub summary: String,
    /// 严重问题生成的跟踪 Issue。
    pub issues: Vec<CreatedReviewIssue>,
    /// 评审产物目录。
    pub artifact_dir: PathBuf,
    /// 本次评审确认的 PR head SHA。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed_head: Option<String>,
    /// GitHub 评审提交失败信息；本地 findings 仍保留用于自动修复。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github_error: Option<String>,
}

/// 一次评审覆盖的范围。
enum ReviewScope {
    /// 全量 PR diff。
    Full,
    /// 只评审自上一轮评审后的增量 diff。
    Incremental {
        base: String,
        head: String,
        diff_path: PathBuf,
        previous_findings_path: PathBuf,
    },
}

impl ReviewScope {
    fn label(&self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Incremental { .. } => "incremental",
        }
    }
}

/// 持久化的评审进度，供后续轮次执行增量评审。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewProgress {
    last_reviewed_head: String,
    reviewed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope: Option<String>,
}

/// 自建 PR 上 GitHub 不允许 `REQUEST_CHANGES`/`APPROVE`，统一降级为 `COMMENT`。
fn github_review_event(desired_event: &str, self_authored: bool) -> String {
    if self_authored && matches!(desired_event, "REQUEST_CHANGES" | "APPROVE") {
        "COMMENT".to_owned()
    } else {
        desired_event.to_owned()
    }
}

fn is_self_review_rejection(error: &str) -> bool {
    error.contains("Can not request changes on your own pull request")
        || error.contains("Can not approve your own pull request")
        || (error.contains("Can not") && error.contains("your own pull request"))
}

fn detect_self_authored(client: &GhClient, repo_root: &Path, meta: &serde_json::Value) -> bool {
    let Some(author) = meta
        .get("author")
        .and_then(|value| value.get("login"))
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|login| !login.is_empty())
    else {
        return false;
    };
    match client.current_user_login(repo_root) {
        Ok(viewer) => viewer.eq_ignore_ascii_case(author),
        Err(error) => {
            eprintln!("[review] 无法确认当前 GitHub 登录账号，按非自建 PR 处理: {error:#}");
            false
        }
    }
}

/// 执行 PR 自动评审。
pub fn run_pr_review(
    repo_root: &Path,
    config: &ConfigBundle,
    pr_number: u64,
    tool_name: &str,
    agent_key: Option<&str>,
    task_id: Option<&str>,
    create_issues: bool,
) -> Result<ReviewOutcome> {
    let reviewer = match agent_key {
        Some(key) => config
            .agents
            .find(key)
            .with_context(|| format!("未找到具名 Agent: {key}"))?,
        None => config
            .agents
            .first_by_role("reviewer")
            .context("agents.yaml 未配置 reviewer 角色 Agent")?,
    };
    if reviewer.role != "reviewer" {
        bail!(
            "Agent {} 的角色是 {}，只有 reviewer 角色可执行 PR 评审",
            reviewer.name,
            reviewer.role
        );
    }
    let tool = config
        .tools
        .get(tool_name)
        .with_context(|| format!("未找到工具适配器: {tool_name}"))?;
    let client = GhClient::from_env();

    let meta_raw = client.pr_view(repo_root, pr_number)?;
    let meta: serde_json::Value =
        serde_json::from_str(&meta_raw).context("解析 gh pr view 输出失败")?;
    let diff = client.pr_diff(repo_root, pr_number)?;

    let artifact_dir = match task_id {
        Some(task_id) => {
            let store = TaskStore::open(repo_root, task_id)?;
            store
                .task_dir
                .join("reviews")
                .join(format!("pr-{pr_number}"))
        }
        None => repo_root
            .join("docs")
            .join("tasks")
            .join(format!("pr-{pr_number}-review")),
    };
    fs::create_dir_all(&artifact_dir)
        .with_context(|| format!("创建评审产物目录失败: {}", artifact_dir.display()))?;
    let meta_path = artifact_dir.join("pr-meta.json");
    let diff_path = artifact_dir.join("pr.diff");
    let incremental_diff_path = artifact_dir.join("pr-incremental.diff");
    let previous_findings_path = artifact_dir.join("previous-findings.json");
    let progress_path = artifact_dir.join("review-progress.json");
    let findings_path = artifact_dir.join("review-findings.json");
    fs::write(&meta_path, serde_json::to_string_pretty(&meta)?)?;

    let head_oid = meta
        .get("headRefOid")
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let previous_progress = fs::read_to_string(&progress_path).ok().and_then(|raw| {
        match serde_json::from_str::<ReviewProgress>(&raw) {
            Ok(progress) => Some(progress),
            Err(error) => {
                eprintln!(
                    "[review] 忽略无法解析的评审进度 {}: {error:#}",
                    progress_path.display()
                );
                None
            }
        }
    });
    let previous_head = previous_progress
        .as_ref()
        .map(|progress| progress.last_reviewed_head.trim().to_owned())
        .filter(|head| !head.is_empty());

    for stale in [&incremental_diff_path, &previous_findings_path] {
        if stale.exists() {
            fs::remove_file(stale)?;
        }
    }
    let previous_findings_snapshot = fs::read(&findings_path).ok();

    let mut scope = ReviewScope::Full;
    if let (Some(base), Some(head)) = (previous_head.as_deref(), head_oid.as_deref()) {
        if base == head {
            eprintln!("[review] PR #{pr_number} head 仍为 {base}，执行全量评审");
        } else if previous_findings_snapshot.is_none() {
            eprintln!("[review] PR #{pr_number} 缺少上一轮 findings，无法增量复审，回退全量评审");
        } else {
            match client.compare_is_ahead(repo_root, base, head) {
                Ok(true) => match client.compare_diff(repo_root, base, head) {
                    Ok(incremental) if !incremental.trim().is_empty() => {
                        let Some(previous_findings) = previous_findings_snapshot.as_ref() else {
                            unreachable!("previous findings checked above");
                        };
                        fs::write(&previous_findings_path, previous_findings)?;
                        fs::write(&incremental_diff_path, &incremental)?;
                        eprintln!(
                            "[review] PR #{pr_number} 增量评审 {base}..{head}（复用上一轮 findings）"
                        );
                        scope = ReviewScope::Incremental {
                            base: base.to_owned(),
                            head: head.to_owned(),
                            diff_path: incremental_diff_path.clone(),
                            previous_findings_path: previous_findings_path.clone(),
                        };
                    }
                    Ok(_) => {
                        eprintln!("[review] PR #{pr_number} 增量范围为空，回退全量评审");
                    }
                    Err(error) => {
                        eprintln!(
                            "[review] PR #{pr_number} 获取增量 diff 失败，回退全量评审: {error:#}"
                        );
                    }
                },
                Ok(false) => {
                    eprintln!(
                        "[review] PR #{pr_number} 历史被改写或非快进更新（force-push/rebase），回退全量评审"
                    );
                }
                Err(error) => {
                    eprintln!(
                        "[review] PR #{pr_number} 校验增量祖先关系失败，回退全量评审: {error:#}"
                    );
                }
            }
        }
    }

    fs::write(&diff_path, &diff)?;
    if findings_path.exists() {
        fs::remove_file(&findings_path)?;
    }

    let prompt = build_review_prompt(
        repo_root,
        config,
        task_id,
        pr_number,
        reviewer.name.as_str(),
        reviewer.id.as_str(),
        &meta,
        &meta_path,
        &diff_path,
        &findings_path,
        &scope,
    )?;
    let prompt_path = artifact_dir.join("prompt.md");
    fs::write(&prompt_path, &prompt)?;
    let timestamp = Utc::now().timestamp_millis();
    let log_path = artifact_dir.join(format!("tool-{tool_name}-review-{timestamp}.log"));
    let args = tool
        .args
        .iter()
        .map(|arg| {
            arg.replace("{prompt}", &prompt)
                .replace("{role}", "reviewer")
                .replace("{agent_id}", &reviewer.id)
                .replace("{task_id}", task_id.unwrap_or(""))
        })
        .collect::<Vec<_>>();
    eprintln!(
        "[review] pr=#{} reviewer={} ({}) tool={tool_name}",
        pr_number, reviewer.name, reviewer.id
    );
    let review_result: Result<ReviewDocument> = (|| {
        let run = run_logged_process(
            &tool.program,
            &args,
            repo_root,
            &tool.env,
            tool.timeout_seconds,
            &log_path,
        )
        .with_context(|| format!("启动评审工具 {tool_name} 失败"))?;
        if !run.success {
            bail!(
                "评审工具 {tool_name} 执行失败（exit={:?}, timeout={}, log={}）",
                run.exit_code,
                run.timed_out,
                log_path.display()
            );
        }
        let findings_raw = fs::read_to_string(&findings_path).with_context(|| {
            format!(
                "评审 Agent 未生成 findings 文件: {}",
                findings_path.display()
            )
        })?;
        let mut document: ReviewDocument = serde_json::from_str(&findings_raw)
            .with_context(|| format!("解析评审 findings JSON 失败: {}", findings_path.display()))?;
        normalize_and_validate(&mut document)?;
        Ok(document)
    })();
    let document = match review_result {
        Ok(document) => document,
        Err(error) => {
            match &previous_findings_snapshot {
                Some(previous) => {
                    if let Err(restore_error) = fs::write(&findings_path, previous) {
                        eprintln!("[review] 恢复上一轮 findings 失败: {restore_error:#}");
                    } else {
                        eprintln!(
                            "[review] 评审失败，已保留上一轮 findings: {}",
                            findings_path.display()
                        );
                    }
                }
                None => {
                    if findings_path.exists() {
                        let _ = fs::remove_file(&findings_path);
                    }
                }
            }
            return Err(error);
        }
    };

    let severe_levels = &config.agents.issue_routing.issue_severities;
    let mut created_issues = Vec::new();
    for (index, finding) in document.findings.iter().enumerate() {
        if !create_issues || !severe_levels.contains(&finding.severity) {
            continue;
        }
        let agent = config
            .agents
            .route_for_file(finding.file.as_deref())
            .with_context(|| {
                format!(
                    "无法为 {} 问题路由负责人（检查 agents.yaml 的 areas/default_agent）",
                    finding.severity
                )
            })?;
        let body_file = artifact_dir.join(format!("issue-{}.md", index + 1));
        let pr_url = meta
            .get("url")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let pr_branch = meta
            .get("headRefName")
            .and_then(|value| value.as_str())
            .unwrap_or("未知分支");
        let location = match (&finding.file, finding.line) {
            (Some(file), Some(line)) => format!("`{file}:{line}`"),
            (Some(file), None) => format!("`{file}`"),
            _ => "（未指定文件）".to_owned(),
        };
        let body = format!(
            "## PR Review Finding\n\n- PR: [#{pr_number}]({pr_url})\n- 所在分支: `{pr_branch}`\n- 严重级别: `{}`\n- 位置: {location}\n- 负责人: {} (`{}`)\n- 处理要求: 直接在 PR 当前分支 `{pr_branch}` 继续修复并推送，不创建新分支、不新建 worktree；修复提交会自动更新该 PR。\n\n## 问题描述\n\n{}\n\n---\n由 Reviewer Agent {} (`{}`) 自动生成。\n",
            finding.severity, agent.name, agent.id, finding.body, reviewer.name, reviewer.id
        );
        fs::write(&body_file, body)?;
        let title = format!("[PR #{pr_number}][{}] {}", finding.severity, finding.title);
        let (number, url) =
            client.create_issue(repo_root, &title, &body_file, agent.github_login.as_deref())?;
        created_issues.push(CreatedReviewIssue {
            number,
            url,
            severity: finding.severity.clone(),
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            assigned_to: agent.github_login.clone(),
        });
    }

    let has_blocking = document
        .findings
        .iter()
        .any(|finding| matches!(finding.severity.as_str(), "P0" | "P1"));
    let event = if has_blocking || document.verdict.as_deref() == Some("request_changes") {
        "REQUEST_CHANGES"
    } else if document.findings.is_empty() && document.verdict.as_deref() == Some("approve") {
        "APPROVE"
    } else {
        "COMMENT"
    };
    let self_authored = detect_self_authored(&client, repo_root, &meta);
    let mut github_event = github_review_event(event, self_authored);
    if github_event != event {
        eprintln!(
            "[review] PR #{pr_number} 由当前 GitHub 账号创建，GitHub 不允许自建 PR 提交 {event}；评审结论保留 {event}，提交事件降级为 {github_event}"
        );
    }
    let body = build_review_body(
        &document,
        reviewer.name.as_str(),
        reviewer.id.as_str(),
        &created_issues,
    );
    let commit_id = meta
        .get("headRefOid")
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let comments = document
        .findings
        .iter()
        .filter_map(|finding| {
            let file = finding.file.as_ref()?;
            let line = finding.line?;
            Some(ReviewComment {
                path: file.clone(),
                line,
                side: "RIGHT",
                body: format!(
                    "**[{}] {}**\n\n{}\n\n— {} (`{}`)\n\n<!-- agent-team-review:{} -->",
                    finding.severity,
                    finding.title,
                    finding.body,
                    reviewer.name,
                    reviewer.id,
                    reviewer.id
                ),
            })
        })
        .collect::<Vec<_>>();
    let mut github_response: Option<String> = None;
    let mut github_error: Option<String> = None;
    let mut include_comments = !comments.is_empty();
    for attempt in 0..4 {
        let payload = ReviewPayload {
            commit_id: commit_id.clone(),
            body: body.clone(),
            event: github_event.clone(),
            comments: if include_comments {
                comments.clone()
            } else {
                Vec::new()
            },
        };
        let payload_name = if attempt == 0 {
            "review-payload.json".to_owned()
        } else if include_comments {
            "review-payload-comment.json".to_owned()
        } else {
            "review-payload-fallback.json".to_owned()
        };
        let payload_path = artifact_dir.join(payload_name);
        fs::write(&payload_path, serde_json::to_string_pretty(&payload)?)?;
        match client.submit_pr_review(repo_root, pr_number, &payload_path) {
            Ok(response) => {
                github_response = Some(response);
                github_error = None;
                break;
            }
            Err(error) => {
                let error_text = format!("{error:#}");
                eprintln!(
                    "[review] GitHub 评审提交失败（event={github_event}, 行内评论={include_comments}）: {error_text}"
                );
                github_error = Some(error_text.clone());
                let self_rejection =
                    github_event != "COMMENT" && is_self_review_rejection(&error_text);
                if self_rejection {
                    eprintln!("[review] 检测到自建 PR 评审拒绝，自动改用 COMMENT 重试");
                    github_event = "COMMENT".to_owned();
                    continue;
                }
                if include_comments {
                    eprintln!("[review] 行内评论提交失败，降级为仅评审正文提交");
                    include_comments = false;
                    continue;
                }
                break;
            }
        }
    }
    if let Some(error) = &github_error {
        eprintln!("[review] GitHub 评审提交失败，保留本地 findings 继续流程: {error}");
    }

    let reviewed_at = Utc::now().to_rfc3339();
    if let Some(head) = head_oid.as_deref() {
        let progress = ReviewProgress {
            last_reviewed_head: head.to_owned(),
            reviewed_at: reviewed_at.clone(),
            scope: Some(scope.label().to_owned()),
        };
        fs::write(
            &progress_path,
            serde_json::to_string_pretty(&progress).with_context(|| "序列化评审进度失败")?,
        )
        .with_context(|| format!("写入评审进度失败: {}", progress_path.display()))?;
    }

    let outcome = ReviewOutcome {
        event: event.to_owned(),
        github_event: github_event.clone(),
        summary: document.summary.clone(),
        issues: created_issues,
        artifact_dir: artifact_dir.clone(),
        reviewed_head: head_oid.clone(),
        github_error: github_error.clone(),
    };
    fs::write(
        artifact_dir.join("review-result.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "reviewer": { "id": reviewer.id, "name": reviewer.name },
            "event": outcome.event,
            "githubEvent": outcome.github_event,
            "selfAuthored": self_authored,
            "githubError": github_error,
            "reviewScope": scope.label(),
            "reviewedHead": head_oid,
            "previousReviewedHead": previous_head,
            "summary": outcome.summary,
            "issues": outcome.issues,
            "githubResponse": github_response,
            "toolLog": log_path,
            "command": format_command(&tool.program, &args),
            "completedAt": reviewed_at,
        }))?,
    )?;
    Ok(outcome)
}

/// 读取并校验评审 findings 文件。
pub(crate) fn load_findings(path: &Path) -> Result<Vec<ReviewFinding>> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("读取评审 findings 失败: {}", path.display()))?;
    let mut document: ReviewDocument = serde_json::from_str(&raw)
        .with_context(|| format!("解析评审 findings JSON 失败: {}", path.display()))?;
    normalize_and_validate(&mut document)?;
    Ok(document.findings)
}

/// 解析并关闭指定 Reviewer Agent 创建的未解决评审线程。
pub(crate) fn resolve_bot_review_threads(
    client: &GhClient,
    repo_root: &Path,
    pr_number: u64,
    reviewer_id: &str,
) -> Result<usize> {
    let (owner, name) = client.repo_name_with_owner(repo_root)?;
    let query = "query($owner:String!,$name:String!,$number:Int!){ repository(owner:$owner,name:$name){ pullRequest(number:$number){ reviewThreads(first:100){ nodes{ id isResolved comments(first:1){ nodes{ body } } } } } } }";
    let owner_arg = format!("owner={owner}");
    let name_arg = format!("name={name}");
    let number_arg = format!("number={pr_number}");
    let query_arg = format!("query={query}");
    let output = client.run(
        repo_root,
        &[
            "api",
            "graphql",
            "-f",
            &query_arg,
            "-f",
            &owner_arg,
            "-f",
            &name_arg,
            "-F",
            &number_arg,
        ],
    )?;
    let value: serde_json::Value =
        serde_json::from_str(&output).context("解析 GitHub reviewThreads 查询失败")?;
    let nodes = value["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let marker = format!("<!-- agent-team-review:{reviewer_id} -->");
    let mutation = "mutation($threadId:ID!){ resolveReviewThread(input:{threadId:$threadId}){ thread{ isResolved } } }";
    let mutation_arg = format!("query={mutation}");
    let mut resolved = 0;
    for node in nodes {
        if node["isResolved"].as_bool() == Some(true) {
            continue;
        }
        let body = node["comments"]["nodes"][0]["body"].as_str().unwrap_or("");
        if !body.contains(&marker) {
            continue;
        }
        let Some(thread_id) = node["id"].as_str() else {
            continue;
        };
        let thread_arg = format!("threadId={thread_id}");
        client.run(
            repo_root,
            &["api", "graphql", "-f", &mutation_arg, "-f", &thread_arg],
        )?;
        resolved += 1;
    }
    Ok(resolved)
}

fn normalize_and_validate(document: &mut ReviewDocument) -> Result<()> {
    for finding in &mut document.findings {
        if !matches!(finding.severity.as_str(), "P0" | "P1" | "P2" | "P3") {
            bail!(
                "评审 findings 包含非法严重级别 `{}`（必须为 P0/P1/P2/P3）",
                finding.severity
            );
        }
        if finding.title.trim().is_empty() || finding.body.trim().is_empty() {
            bail!("评审 findings 的 title/body 不能为空");
        }
        if let Some(file) = &finding.file {
            let normalized = file.trim().trim_start_matches("./").replace('\\', "/");
            if normalized.is_empty() {
                finding.file = None;
            } else {
                finding.file = Some(normalized);
            }
        }
    }
    Ok(())
}

fn build_review_body(
    document: &ReviewDocument,
    reviewer_name: &str,
    reviewer_id: &str,
    issues: &[CreatedReviewIssue],
) -> String {
    let mut body = String::from("## 自动评审摘要\n\n");
    if document.summary.trim().is_empty() {
        body.push_str("Reviewer Agent 未提供额外摘要。\n");
    } else {
        body.push_str(document.summary.trim());
        body.push('\n');
    }
    body.push_str(&format!(
        "\n评审 Agent：{} (`{}`)\n",
        reviewer_name, reviewer_id
    ));
    if document.findings.is_empty() {
        body.push_str("\n未发现需要标记的问题。\n");
    } else {
        body.push_str("\n## Findings\n\n");
        for finding in &document.findings {
            let location = match (&finding.file, finding.line) {
                (Some(file), Some(line)) => format!(" `{file}:{line}`"),
                (Some(file), None) => format!(" `{file}`"),
                _ => String::new(),
            };
            body.push_str(&format!(
                "- **[{}]** {}{}: {}\n",
                finding.severity, finding.title, location, finding.body
            ));
        }
    }
    if !issues.is_empty() {
        body.push_str("\n## 跟踪 Issue\n\n");
        for issue in issues {
            body.push_str(&format!(
                "- #{} [{}] 已路由给 {} (`{}`, assignee={})\n",
                issue.number,
                issue.severity,
                issue.agent_name,
                issue.agent_id,
                issue.assigned_to.as_deref().unwrap_or("未配置 GitHub 账号")
            ));
        }
    }
    body
}

#[allow(clippy::too_many_arguments)]
fn build_review_prompt(
    repo_root: &Path,
    config: &ConfigBundle,
    task_id: Option<&str>,
    pr_number: u64,
    reviewer_name: &str,
    reviewer_id: &str,
    meta: &serde_json::Value,
    meta_path: &Path,
    diff_path: &Path,
    findings_path: &Path,
    scope: &ReviewScope,
) -> Result<String> {
    let role_path = repo_root.join("agent-team/roles/reviewer.md");
    let role_text = fs::read_to_string(&role_path)
        .with_context(|| format!("读取 Reviewer 角色失败: {}", role_path.display()))?;
    let title = meta
        .get("title")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let pr_url = meta
        .get("url")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let pr_branch = meta
        .get("headRefName")
        .and_then(|value| value.as_str())
        .unwrap_or("unknown");
    let relative = |path: &Path| -> String {
        path.strip_prefix(repo_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    };
    let mut prompt = String::new();
    prompt.push_str(role_text.trim());
    prompt.push_str("\n\n---\n\n# PR Review Session\n\n");
    prompt.push_str(&format!(
        "- Reviewer Agent: {} (`{}`)\n- PR: [#{} {}]({})\n- PR head commit: {}\n",
        reviewer_name,
        reviewer_id,
        pr_number,
        title,
        pr_url,
        meta.get("headRefOid")
            .and_then(|value| value.as_str())
            .unwrap_or("unknown")
    ));
    prompt.push_str(&format!(
        "- PR 分支: `{pr_branch}`（问题修复必须继续在同一分支，不创建新分支）\n",
    ));
    if let Some(task_id) = task_id {
        prompt.push_str(&format!("- 关联任务: `{task_id}`\n"));
        let task_dir = repo_root.join("docs/tasks").join(task_id);
        for artifact in [
            "brief.md",
            "design.md",
            "test-plan.md",
            "product-review.md",
            "release.md",
        ] {
            let path = task_dir.join(artifact);
            if path.is_file() {
                prompt.push_str(&format!("- 任务上下文: `{}`\n", relative(&path)));
            }
        }
        if let Ok(store) = TaskStore::open(repo_root, task_id)
            && let Ok(state) = store.load()
        {
            prompt.push_str(&format_task_line(&state));
        }
    }
    prompt.push_str("\n## 评审输入文件\n\n");
    match scope {
        ReviewScope::Full => {
            prompt.push_str("- 评审范围: 全量评审\n");
            prompt.push_str(&format!(
                "- PR 元数据: `{}`\n- PR diff: `{}`\n",
                relative(meta_path),
                relative(diff_path)
            ));
            prompt.push_str(
                "\n请读取上述文件，基于完整 diff 做独立代码评审，不要修改任何业务代码。\n\n",
            );
        }
        ReviewScope::Incremental {
            base,
            head,
            diff_path: incremental_diff_path,
            previous_findings_path,
        } => {
            prompt.push_str(&format!(
                "- 评审范围: 增量评审 `{base}..{head}`（上一轮已评审到 `{base}`）\n"
            ));
            prompt.push_str(&format!(
                "- PR 元数据: `{}`\n- 增量 diff: `{}`\n- 完整 PR diff（仅供上下文）: `{}`\n",
                relative(meta_path),
                relative(incremental_diff_path),
                relative(diff_path)
            ));
            prompt.push_str(&format!(
                "- 上一轮 findings: `{}`\n",
                relative(previous_findings_path)
            ));
            prompt.push_str(&format!(
                "\n这是增量复审：请重点审查自 `{base}` 之后新增的提交与变更，并核对上一轮 findings 是否已解决；只报告仍然存在或新增的问题，不要重复报告已修复的问题。不要修改任何业务代码。\n\n"
            ));
        }
    }
    prompt.push_str("## 输出契约\n\n");
    prompt.push_str(&format!(
        "必须将合法 JSON 写入 `{}`，结构如下（不要写额外文本）：\n\n\
```json\n\
{{\n\
  \"summary\": \"简短评审摘要\",\n\
  \"verdict\": \"request_changes | approve | comment\",\n\
  \"findings\": [\n\
    {{\n\
      \"severity\": \"P0 | P1 | P2 | P3\",\n\
      \"file\": \"相对仓库路径，可为空\",\n\
      \"line\": 123,\n\
      \"title\": \"问题标题\",\n\
      \"body\": \"问题原因、影响与修复建议\"\n\
    }}\n\
  ]\n\
}}\n\
```\n\n\
规则：\n\
1. 每个 finding 必须使用 P0/P1/P2/P3 之一；\n\
2. 能定位到代码行时必须填写 file 和 line；\n\
3. findings 只报告真实问题，并引用 diff 中的证据；\n\
4. 不要修改业务代码，只写评审 JSON 文件和必要的评审临时文件。\n",
        relative(findings_path)
    ));
    if let Some(agent) = config.agents.first_by_role("reviewer") {
        prompt.push_str(&format!(
            "\n评审 Agent 名称: {} (`{}`)，如发现问题请在 JSON 中保持明确、可执行。\n",
            agent.name, agent.id
        ));
    }
    Ok(prompt)
}

fn format_task_line(state: &TaskState) -> String {
    format!(
        "- 任务状态: phase=`{}`, branch=`{}`, worktree=`{}`\n",
        state.phase, state.branch, state.worktree
    )
}

#[cfg(test)]
mod tests {
    use super::{
        ReviewDocument, ReviewScope, build_review_body, build_review_prompt, github_review_event,
        is_self_review_rejection, normalize_and_validate,
    };
    use crate::config::ConfigBundle;
    use std::{fs, path::Path};

    #[test]
    fn detects_git_hub_self_review_rejections() {
        assert!(is_self_review_rejection(
            "gh: Unprocessable Entity (HTTP 422) Review Can not request changes on your own pull request"
        ));
        assert!(is_self_review_rejection(
            "Review Can not approve your own pull request"
        ));
        assert!(!is_self_review_rejection("Line could not be resolved"));
    }

    #[test]
    fn downgrades_self_authored_review_events_to_comment() {
        assert_eq!(github_review_event("REQUEST_CHANGES", true), "COMMENT");
        assert_eq!(github_review_event("APPROVE", true), "COMMENT");
        assert_eq!(github_review_event("COMMENT", true), "COMMENT");
        assert_eq!(
            github_review_event("REQUEST_CHANGES", false),
            "REQUEST_CHANGES"
        );
        assert_eq!(github_review_event("APPROVE", false), "APPROVE");
    }

    #[test]
    fn normalizes_and_rejects_invalid_review_findings() {
        let mut document: ReviewDocument = serde_json::from_str(
            r#"{
                "summary":"found bug",
                "verdict":"request_changes",
                "findings":[{
                    "severity":"P1",
                    "file":"./trade-web/src/lib.rs",
                    "line":12,
                    "title":"Bug",
                    "body":"Fix it"
                }]
            }"#,
        )
        .expect("parse document");
        normalize_and_validate(&mut document).expect("validate");
        assert_eq!(
            document.findings[0].file.as_deref(),
            Some("trade-web/src/lib.rs")
        );
        let body = build_review_body(&document, "Critic", "reviewer", &[]);
        assert!(body.contains("P1"));
        assert!(body.contains("Critic"));
        document.findings[0].severity = "BAD".to_owned();
        assert!(normalize_and_validate(&mut document).is_err());
    }

    #[test]
    fn review_prompt_lists_product_review_artifact_context() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        let config = ConfigBundle::load(repo_root).expect("load config");
        let root =
            std::env::temp_dir().join(format!("teamctl-review-prompt-{}", uuid::Uuid::new_v4()));
        let task_dir = root.join("docs/tasks/feature-test");
        fs::create_dir_all(root.join("agent-team/roles")).expect("create role dir");
        fs::create_dir_all(&task_dir).expect("create task dir");
        fs::write(root.join("agent-team/roles/reviewer.md"), "# Reviewer\n")
            .expect("write reviewer role");
        fs::write(
            task_dir.join("product-review.md"),
            "# 产品审核报告\n\n- 结论：**通过**\n",
        )
        .expect("write product review");
        let meta = serde_json::json!({
            "title": "Test PR",
            "url": "https://example.com/pull/1",
            "headRefName": "feat/test",
            "headRefOid": "abc123"
        });
        let prompt = build_review_prompt(
            &root,
            &config,
            Some("feature-test"),
            1,
            "Critic",
            "reviewer",
            &meta,
            &root.join("meta.json"),
            &root.join("diff.patch"),
            &root.join("findings.json"),
            &ReviewScope::Full,
        )
        .expect("review prompt");
        let _ = fs::remove_dir_all(&root);
        assert!(
            prompt.contains("docs/tasks/feature-test/product-review.md"),
            "{prompt}"
        );
    }
}
