//! GitHub CLI (`gh`) 集成：同步 Issue、评论进度与生成 PR。

use std::{fs, path::Path, process::Command};

use anyhow::{Context, Result, bail};

use crate::{
    branch,
    config::ConfigBundle,
    git,
    state::{TaskState, TaskStore, now_string},
};

/// PR 状态检查汇总。
#[derive(Debug, Clone)]
pub struct PrChecks {
    /// 通过数量。
    pub passed: usize,
    /// 等待中数量。
    pub pending: usize,
    /// 失败数量。
    pub failed: usize,
    /// 检查名称与 bucket 摘要。
    pub detail: String,
}

impl PrChecks {
    /// 是否所有必需检查已通过且至少存在一个检查。
    pub fn is_ready(&self) -> bool {
        self.passed > 0 && self.pending == 0 && self.failed == 0
    }
}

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
                "number,title,body,state,isDraft,mergeable,headRefName,baseRefName,headRefOid,url,files,author",
            ],
        )
    }

    /// 读取当前 `gh` 登录的 GitHub 账号。
    pub fn current_user_login(&self, cwd: &Path) -> Result<String> {
        let login = self.run(cwd, &["api", "user", "--jq", ".login"])?;
        if login.trim().is_empty() {
            bail!("gh api user 未返回当前登录账号");
        }
        Ok(login.trim().to_owned())
    }

    /// 判断 `base` 是否为 `head` 的祖先（`head` 快进领先于 `base`）。
    pub fn compare_is_ahead(&self, cwd: &Path, base: &str, head: &str) -> Result<bool> {
        let endpoint = format!("repos/{{owner}}/{{repo}}/compare/{base}...{head}");
        let status = self.run(cwd, &["api", &endpoint, "--jq", ".status"])?;
        Ok(status.trim() == "ahead")
    }

    /// 读取两个提交之间的增量 diff。
    pub fn compare_diff(&self, cwd: &Path, base: &str, head: &str) -> Result<String> {
        let endpoint = format!("repos/{{owner}}/{{repo}}/compare/{base}...{head}");
        self.run(
            cwd,
            &[
                "api",
                "-H",
                "Accept: application/vnd.github.diff",
                &endpoint,
            ],
        )
    }

    /// 列出所有打开的 PR 编号。
    pub fn list_open_prs(&self, cwd: &Path) -> Result<Vec<u64>> {
        let output = self.run(cwd, &["pr", "list", "--state", "open", "--json", "number"])?;
        let items: Vec<serde_json::Value> =
            serde_json::from_str(&output).context("解析 gh pr list 输出失败")?;
        Ok(items
            .into_iter()
            .filter_map(|item| item.get("number").and_then(|value| value.as_u64()))
            .collect())
    }

    /// 查询 PR checks 状态。
    pub fn pr_checks(&self, cwd: &Path, pr_number: u64) -> Result<PrChecks> {
        let number = pr_number.to_string();
        let mut command = Command::new(&self.program);
        command
            .args(&self.prefix_args)
            .args(["pr", "checks", &number, "--json", "name,state,bucket"])
            .current_dir(cwd);
        let output = command
            .output()
            .with_context(|| format!("执行 {} pr checks 失败", self.program))?;
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if stdout.is_empty() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Ok(PrChecks {
                passed: 0,
                pending: 1,
                failed: 0,
                detail: format!("尚未获取到 checks: {}", stderr.trim()),
            });
        }
        let items: Vec<serde_json::Value> =
            serde_json::from_str(&stdout).context("解析 gh pr checks 输出失败")?;
        let mut passed = 0;
        let mut pending = 0;
        let mut failed = 0;
        let mut detail = Vec::new();
        for item in items {
            let name = item
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or("unknown");
            let bucket = item
                .get("bucket")
                .and_then(|value| value.as_str())
                .unwrap_or("pending");
            match bucket {
                "pass" => passed += 1,
                "pending" => pending += 1,
                _ => failed += 1,
            }
            detail.push(format!("{name}:{bucket}"));
        }
        Ok(PrChecks {
            passed,
            pending,
            failed,
            detail: detail.join(", "),
        })
    }

    /// 合并 PR。
    pub fn merge_pr(
        &self,
        cwd: &Path,
        pr_number: u64,
        head_sha: Option<&str>,
        method: &str,
        delete_branch: bool,
    ) -> Result<String> {
        let number = pr_number.to_string();
        let mut args = vec!["pr".to_owned(), "merge".to_owned(), number];
        match method {
            "squash" => args.push("--squash".to_owned()),
            "merge" => args.push("--merge".to_owned()),
            "rebase" => args.push("--rebase".to_owned()),
            other => bail!("不支持的合并方式: {other}"),
        }
        if delete_branch {
            args.push("--delete-branch".to_owned());
        }
        if let Some(sha) = head_sha {
            args.push("--match-head-commit".to_owned());
            args.push(sha.to_owned());
        }
        let arg_refs = args.iter().map(String::as_str).collect::<Vec<_>>();
        self.run(cwd, &arg_refs)
    }

    /// 读取当前仓库的 `owner/name`。
    pub fn repo_name_with_owner(&self, cwd: &Path) -> Result<(String, String)> {
        let output = self.run(
            cwd,
            &[
                "repo",
                "view",
                "--json",
                "nameWithOwner",
                "--jq",
                ".nameWithOwner",
            ],
        )?;
        let (owner, name) = output
            .split_once('/')
            .with_context(|| format!("无法解析仓库名称: {output}"))?;
        Ok((owner.to_owned(), name.to_owned()))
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

    let should_create_pr =
        create_pr || matches!(state.phase.as_str(), "ready_for_release" | "released");
    // PR 预检必须在任何推送/gh 写操作之前完成。
    let pr_target = if should_create_pr && state.github.pr_number.is_none() {
        let target = branch::resolve_pr_target(&state.branch, &config.team)?;
        if !git::branch_ref_exists(&store.repo_root, &target)? {
            bail!("目标分支不存在: `{target}`；请先创建/同步目标分支");
        }
        Some(target)
    } else {
        None
    };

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

    if let Some(target) = pr_target {
        git::run_git(&worktree, &["push", "-u", "origin", &state.branch])
            .with_context(|| format!("推送任务分支失败: {}", state.branch))?;
        let release_file = store.task_dir.join("release.md");
        let body_file = if release_file.is_file() {
            release_file
        } else {
            store.task_dir.join("brief.md")
        };
        let base_body = if body_file.is_file() {
            fs::read_to_string(&body_file)
                .with_context(|| format!("读取 PR 正文文件失败: {}", body_file.display()))?
        } else {
            String::new()
        };
        let pr_body_file = store.task_dir.join("pr-body.md");
        let pr_body = append_closing_keyword(&base_body, issue_number.as_str());
        fs::write(&pr_body_file, pr_body)
            .with_context(|| format!("写入 PR 正文文件失败: {}", pr_body_file.display()))?;
        let body_arg = pr_body_file.to_string_lossy().into_owned();
        let title = format!("{} ({})", state.title, state.task_id);
        let output = client.run(
            &worktree,
            &[
                "pr",
                "create",
                "--base",
                &target,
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

/// GitHub 支持的 Issue 关闭关键字，大小写不敏感。
const CLOSING_KEYWORDS: [&str; 9] = [
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

/// 在 PR 正文末尾追加 GitHub 关闭 Issue 关键字，避免同一关键字重复出现。
fn append_closing_keyword(body: &str, issue_number: &str) -> String {
    let keyword = format!("Closes #{issue_number}");
    let trimmed = body.trim_end();
    if contains_closing_keyword(body, issue_number) {
        return format!("{trimmed}\n");
    }
    if trimmed.is_empty() {
        format!("{keyword}\n")
    } else {
        format!("{trimmed}\n\n{keyword}\n")
    }
}

/// 判断正文中是否存在会关闭指定 Issue 的有效 GitHub 关闭关键字。
///
/// 忽略 fenced code block 与行内代码中的示例文本，并兼容 close/fix/resolve
/// 的全部关键字变体、可选冒号及多 Issue 列表写法。
fn contains_closing_keyword(body: &str, issue_number: &str) -> bool {
    let mut fence: Option<(u8, usize)> = None;
    for line in body.lines() {
        if let Some((marker, len)) = fence {
            if is_closing_fence(line, marker, len) {
                fence = None;
            }
            continue;
        }
        if let Some(open) = opening_fence(line) {
            fence = Some(open);
            continue;
        }
        let visible = strip_inline_code(line);
        if line_closes_issue(&visible, issue_number) {
            return true;
        }
    }
    false
}

fn opening_fence(line: &str) -> Option<(u8, usize)> {
    let bytes = line.as_bytes();
    let indent = bytes.iter().take_while(|byte| **byte == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let rest_bytes = rest.as_bytes();
    let marker = *rest_bytes.first()?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let len = rest_bytes
        .iter()
        .take_while(|byte| **byte == marker)
        .count();
    if len < 3 {
        return None;
    }
    if marker == b'`' && rest[len..].contains('`') {
        return None;
    }
    Some((marker, len))
}

fn is_closing_fence(line: &str, marker: u8, len: usize) -> bool {
    let bytes = line.as_bytes();
    let indent = bytes.iter().take_while(|byte| **byte == b' ').count();
    if indent > 3 {
        return false;
    }
    let rest = &bytes[indent..];
    let count = rest.iter().take_while(|byte| **byte == marker).count();
    count >= len
        && rest[count..]
            .iter()
            .all(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
}

fn strip_inline_code(line: &str) -> String {
    let mut visible = String::with_capacity(line.len());
    let mut cursor = 0;
    while let Some(rel) = line[cursor..].find('`') {
        let start = cursor + rel;
        let run = line.as_bytes()[start..]
            .iter()
            .take_while(|byte| **byte == b'`')
            .count();
        let search_start = start + run;
        let mut probe = search_start;
        let mut close = None;
        while let Some(rel) = line[probe..].find('`') {
            let pos = probe + rel;
            let close_run = line.as_bytes()[pos..]
                .iter()
                .take_while(|byte| **byte == b'`')
                .count();
            if close_run == run {
                close = Some(pos + close_run);
                break;
            }
            probe = pos + close_run;
        }
        if let Some(end) = close {
            visible.push_str(&line[cursor..start]);
            visible.push(' ');
            cursor = end;
        } else {
            visible.push_str(&line[cursor..search_start]);
            cursor = search_start;
        }
    }
    visible.push_str(&line[cursor..]);
    visible
}

fn line_closes_issue(line: &str, issue_number: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let target = issue_number.parse::<u64>().ok();
    let mut pos = 0;
    while pos < bytes.len() {
        if bytes[pos].is_ascii_alphabetic()
            && (pos == 0 || !is_word_byte(bytes[pos - 1]))
            && let Some(keyword_len) = matching_keyword_at(bytes, pos)
        {
            if references_issue(&lower, pos + keyword_len, target) {
                return true;
            }
            pos += keyword_len;
            continue;
        }
        pos += 1;
    }
    false
}

fn references_issue(line: &str, start: usize, target: Option<u64>) -> bool {
    let Some(target) = target else {
        return false;
    };
    let bytes = line.as_bytes();
    let mut pos = skip_ascii_whitespace(bytes, start);
    if bytes.get(pos) == Some(&b':') {
        pos += 1;
    }
    loop {
        // 消费可选冒号、后续关键字及 "and" 连接词，定位下一个 Issue 引用。
        loop {
            pos = skip_ascii_whitespace(bytes, pos);
            if let Some(keyword_len) = matching_keyword_at(bytes, pos) {
                pos = skip_ascii_whitespace(bytes, pos + keyword_len);
                if bytes.get(pos) == Some(&b':') {
                    pos += 1;
                }
                continue;
            }
            if starts_with_word(bytes, pos, b"and") {
                pos += 3;
                continue;
            }
            break;
        }
        if bytes.get(pos) != Some(&b'#') {
            return false;
        }
        let digits_start = pos + 1;
        let mut digits_end = digits_start;
        while digits_end < bytes.len() && bytes[digits_end].is_ascii_digit() {
            digits_end += 1;
        }
        if digits_end == digits_start {
            return false;
        }
        if line[digits_start..digits_end]
            .parse::<u64>()
            .is_ok_and(|number| number == target)
        {
            return true;
        }
        let after_digits = digits_end;
        pos = skip_ascii_whitespace(bytes, after_digits);
        if bytes.get(pos) == Some(&b',') {
            pos += 1;
            continue;
        }
        if pos > after_digits && bytes.get(pos) == Some(&b'#') {
            continue;
        }
        if matching_keyword_at(bytes, pos).is_some() || starts_with_word(bytes, pos, b"and") {
            continue;
        }
        return false;
    }
}

fn matching_keyword_at(bytes: &[u8], pos: usize) -> Option<usize> {
    if pos > 0 && is_word_byte(bytes[pos - 1]) {
        return None;
    }
    for keyword in CLOSING_KEYWORDS {
        let keyword_bytes = keyword.as_bytes();
        if bytes.get(pos..pos + keyword_bytes.len()) == Some(keyword_bytes) {
            let end = pos + keyword_bytes.len();
            if bytes.get(end).is_none_or(|byte| !is_word_byte(*byte)) {
                return Some(keyword_bytes.len());
            }
        }
    }
    None
}

fn starts_with_word(bytes: &[u8], pos: usize, word: &[u8]) -> bool {
    if pos > 0 && is_word_byte(bytes[pos - 1]) {
        return false;
    }
    if bytes.get(pos..pos + word.len()) != Some(word) {
        return false;
    }
    bytes
        .get(pos + word.len())
        .is_none_or(|byte| !is_word_byte(*byte))
}

fn skip_ascii_whitespace(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'\r') {
        pos += 1;
    }
    pos
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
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
    use super::{append_closing_keyword, extract_url, parse_url_number};

    #[test]
    fn parses_github_urls_and_numbers() {
        let output = "Create PR\nhttps://github.com/example/repo/pull/42\n";
        let url = extract_url(output).expect("url");
        assert_eq!(url, "https://github.com/example/repo/pull/42");
        assert_eq!(parse_url_number(&url).expect("number"), 42);
    }

    #[test]
    fn appends_closing_keyword_without_duplicating() {
        assert_eq!(
            append_closing_keyword("# 发布说明\n\n- 变更\n", "23"),
            "# 发布说明\n\n- 变更\n\nCloses #23\n"
        );
        assert_eq!(append_closing_keyword("", "7"), "Closes #7\n");
        assert_eq!(
            append_closing_keyword("正文\n\n  closes #23  \n", "23"),
            "正文\n\n  closes #23\n"
        );
        assert_eq!(
            append_closing_keyword("Closes #24\n\n### 摘要", "23"),
            "Closes #24\n\n### 摘要\n\nCloses #23\n"
        );
    }

    #[test]
    fn recognizes_equivalent_closing_keywords_and_issue_lists() {
        for body in [
            "Fixes #23",
            "Resolves #23",
            "Closed #23",
            "fix: #23",
            "Closes #23, #24",
            "Closes #24, #23",
            "Closes #23 and #24",
            "Closes #23, fixes #24",
            "Closes #24, resolves #23",
            "Fixes #24 #23",
        ] {
            assert_eq!(
                append_closing_keyword(body, "23"),
                format!("{body}\n"),
                "应识别已有等价关闭写法: {body}"
            );
        }
        assert_eq!(
            append_closing_keyword("Fixes #230", "23"),
            "Fixes #230\n\nCloses #23\n"
        );
        assert_eq!(
            append_closing_keyword("Closes #24 and #25", "23"),
            "Closes #24 and #25\n\nCloses #23\n"
        );
    }

    #[test]
    fn ignores_closing_keywords_inside_code_blocks() {
        assert_eq!(
            append_closing_keyword("```markdown\nCloses #23\n```\n", "23"),
            "```markdown\nCloses #23\n```\n\nCloses #23\n"
        );
        assert_eq!(
            append_closing_keyword("~~~\nFixes #23, #24\n~~~", "23"),
            "~~~\nFixes #23, #24\n~~~\n\nCloses #23\n"
        );
        assert_eq!(
            append_closing_keyword("示例 `Closes #23` 用法", "23"),
            "示例 `Closes #23` 用法\n\nCloses #23\n"
        );
        assert_eq!(
            append_closing_keyword("```markdown\nCloses #23\n```\n\nFixes #23\n", "23"),
            "```markdown\nCloses #23\n```\n\nFixes #23\n"
        );
    }
}
