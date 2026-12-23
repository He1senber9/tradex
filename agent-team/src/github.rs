//! GitHub CLI (`gh`) 集成：同步 Issue、评论进度与生成 PR。

use std::{path::Path, process::Command};

use anyhow::{Context, Result, bail};

use crate::{
    config::ConfigBundle,
    git,
    state::{TaskState, TaskStore, now_string},
};

/// `gh` 调用客户端。
pub struct GhClient {
    program: String,
    prefix_args: Vec<String>,
}

impl GhClient {
    /// 从环境变量 `TEAMCTL_GH_BIN` / `TEAMCTL_GH_PREFIX_ARGS` 或默认 `gh` 创建客户端。
    pub fn from_env() -> Self {
        let program = std::env::var("TEAMCTL_GH_BIN").unwrap_or_else(|_| "gh".to_owned());
        let prefix_args = std::env::var("TEAMCTL_GH_PREFIX_ARGS")
            .map(|value| {
                value
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Self {
            program,
            prefix_args,
        }
    }

    /// 执行 `gh` 命令并返回裁剪后的标准输出。
    pub fn run(&self, cwd: &Path, args: &[&str]) -> Result<String> {
        let mut command = Command::new(&self.program);
        command.args(&self.prefix_args).args(args).current_dir(cwd);
        let output = command
            .output()
            .with_context(|| format!("执行 {} 失败: cwd={}", self.program, cwd.display()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            bail!(
                "{} {} 失败: {} {}",
                self.program,
                args.join(" "),
                stderr.trim(),
                stdout.trim()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    /// 从 `gh issue create` 输出中解析 Issue URL。
    pub fn create_issue(
        &self,
        cwd: &Path,
        title: &str,
        body_file: &Path,
        assignee: Option<&str>,
    ) -> Result<(u64, String)> {
        let body_file_arg = body_file.to_string_lossy().into_owned();
        let mut args = vec![
            "issue".to_owned(),
            "create".to_owned(),
            "--title".to_owned(),
            title.to_owned(),
            "--body-file".to_owned(),
            body_file_arg,
        ];
        if let Some(login) = assignee.map(str::trim).filter(|login| !login.is_empty()) {
            args.push("--assignee".to_owned());
            args.push(login.to_owned());
        }
        let arg_refs = args.iter().map(String::as_str).collect::<Vec<_>>();
        let output = self.run(cwd, &arg_refs)?;
        let url = extract_url(&output)
            .with_context(|| format!("无法从 gh issue create 输出解析 Issue URL: {output}"))?;
        let number = parse_url_number(&url)?;
        Ok((number, url))
    }

    /// 给 Issue 添加评论。
    pub fn comment_issue(&self, cwd: &Path, issue_number: &str, body: &str) -> Result<()> {
        self.run(cwd, &["issue", "comment", issue_number, "--body", body])?;
        Ok(())
    }

    /// 将 Issue 指派给指定 GitHub 账号。
    pub fn assign_issue(&self, cwd: &Path, issue_number: &str, login: &str) -> Result<()> {
        self.run(
            cwd,
            &["issue", "edit", issue_number, "--add-assignee", login],
        )?;
        Ok(())
    }

    /// 读取 PR 元数据 JSON。
    pub fn pr_view(&self, cwd: &Path, pr_number: u64) -> Result<String> {
        let number = pr_number.to_string();
        self.run(
            cwd,
            &[
                "pr",
                "view",
                &number,
                "--json",
                "number,title,body,headRefName,baseRefName,headRefOid,url,files",
            ],
        )
    }

    /// 读取 PR diff 文本。
    pub fn pr_diff(&self, cwd: &Path, pr_number: u64) -> Result<String> {
        let number = pr_number.to_string();
        self.run(cwd, &["pr", "diff", &number])
    }

    /// 提交带行内评论的 PR Review。
    pub fn submit_pr_review(
        &self,
        cwd: &Path,
        pr_number: u64,
        payload_file: &Path,
    ) -> Result<String> {
        let number = pr_number.to_string();
        let payload_arg = payload_file.to_string_lossy().into_owned();
        let endpoint = format!("repos/{{owner}}/{{repo}}/pulls/{number}/reviews");
        self.run(
            cwd,
            &[
                "api",
                "--method",
                "POST",
                &endpoint,
                "--input",
                &payload_arg,
            ],
        )
    }
}

/// 同步 Issue、状态评论，并在需要时创建 PR。
pub fn sync_github(store: &TaskStore, config: &ConfigBundle, create_pr: bool) -> Result<TaskState> {
    let _lock = store.lock()?;
    let mut state = store.load()?;
    let client = GhClient::from_env();
    let worktree = git::resolve_worktree(&store.repo_root, &state.worktree);
    if !worktree.is_dir() {
        bail!("任务 worktree 不存在: {}", worktree.display());
    }

    if state.github.issue_number.is_none() {
        let brief = store.task_dir.join("brief.md");
        let (number, url) = client.create_issue(&worktree, &state.title, &brief, None)?;
        state.github.issue_number = Some(number);
        state.github.issue_url = Some(url.clone());
        state.updated_at = now_string();
        store.save(&state)?;
        store.append_event(&store.state_event(
            "github_issue_created",
            "teamctl",
            serde_json::json!({ "number": number, "url": url }),
        ))?;
    }

    let issue_number = state
        .github
        .issue_number
        .context("GitHub Issue 尚未创建")?
        .to_string();
    let comment = build_progress_comment(&state);
    client.comment_issue(&worktree, &issue_number, &comment)?;
    store.append_event(&store.state_event(
        "github_issue_synced",
        "teamctl",
        serde_json::json!({ "issue": issue_number, "phase": state.phase }),
    ))?;

    let should_create_pr =
        create_pr || matches!(state.phase.as_str(), "ready_for_release" | "released");
    if should_create_pr && state.github.pr_number.is_none() {
        if state.branch == config.team.default_branch {
            bail!(
                "安全保护：禁止为默认分支 `{}` 创建 PR",
                config.team.default_branch
            );
        }
        git::run_git(&worktree, &["push", "-u", "origin", &state.branch])
            .with_context(|| format!("推送任务分支失败: {}", state.branch))?;
        let release_file = store.task_dir.join("release.md");
        let body_file = if release_file.is_file() {
            release_file
        } else {
            store.task_dir.join("brief.md")
        };
        let body_arg = body_file.to_string_lossy().into_owned();
        let title = format!("{} ({})", state.title, state.task_id);
        let output = client.run(
            &worktree,
            &[
                "pr",
                "create",
                "--base",
                &config.team.default_branch,
                "--head",
                &state.branch,
                "--title",
                &title,
                "--body-file",
                &body_arg,
            ],
        )?;
        let url = extract_url(&output)
            .with_context(|| format!("无法从 gh pr create 输出解析 PR URL: {output}"))?;
        let number = parse_url_number(&url)?;
        state.github.pr_number = Some(number);
        state.github.pr_url = Some(url.clone());
        state.updated_at = now_string();
        store.save(&state)?;
        store.append_event(&store.state_event(
            "github_pr_created",
            "teamctl",
            serde_json::json!({ "number": number, "url": url }),
        ))?;
    }

    state.updated_at = now_string();
    store.save(&state)?;
    Ok(state)
}

fn build_progress_comment(state: &TaskState) -> String {
    let mut lines = vec![
        format!("任务 `{}` 状态同步", state.task_id),
        String::new(),
        format!("- 当前阶段：`{}`", state.phase),
        format!("- 分支：`{}`", state.branch),
        format!("- 基线：`{}`", state.base_branch),
    ];
    if !state.gates.is_empty() {
        lines.push(String::new());
        lines.push("最近门禁结果：".to_owned());
        for (name, record) in &state.gates {
            lines.push(format!(
                "- `{name}`：{}（exit={:?}, log=`{}`）",
                record.status, record.exit_code, record.log
            ));
        }
    }
    lines.join("\n")
}

fn extract_url(output: &str) -> Option<String> {
    output
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| line.starts_with("https://") || line.starts_with("http://"))
        .map(str::to_owned)
}

fn parse_url_number(url: &str) -> Result<u64> {
    let trimmed = url.trim_end_matches('/');
    let Some(last) = trimmed.rsplit('/').next() else {
        bail!("无法解析 GitHub URL 编号: {url}");
    };
    last.parse::<u64>()
        .with_context(|| format!("无法解析 GitHub URL 编号: {url}"))
}

#[cfg(test)]
mod tests {
    use super::{extract_url, parse_url_number};

    #[test]
    fn parses_github_urls_and_numbers() {
        let output = "Create PR\nhttps://github.com/example/repo/pull/42\n";
        let url = extract_url(output).expect("url");
        assert_eq!(url, "https://github.com/example/repo/pull/42");
        assert_eq!(parse_url_number(&url).expect("number"), 42);
    }
}
