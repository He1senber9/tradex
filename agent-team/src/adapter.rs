//! 外部 Coding Agent CLI 适配：提示词组装、直接 CLI 调用与日志记录。

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::Utc;

use crate::{
    config::{ConfigBundle, ToolConfig},
    git,
    process::{format_command, run_logged_process},
    state::{TaskState, TaskStore},
};

/// 为指定角色和任务组装跨工具可复用的提示词。
pub fn build_prompt(
    store: &TaskStore,
    config: &ConfigBundle,
    state: &TaskState,
    role: &str,
) -> Result<String> {
    let role_path = config
        .repo_root
        .join("agent-team")
        .join("roles")
        .join(format!("{role}.md"));
    let role_text = fs::read_to_string(&role_path)
        .with_context(|| format!("读取角色定义失败: {}", role_path.display()))?;
    let mut prompt = String::new();
    prompt.push_str(role_text.trim());
    prompt.push_str("\n\n---\n\n# 任务上下文\n\n");
    prompt.push_str(&format!(
        "- 任务 ID：`{}`\n- 任务类型：`{}`\n- 标题：{}\n- 当前阶段：`{}`\n- 分支：`{}`\n- worktree：`{}`\n- 基线：`{} -> {}/{}\n",
        state.task_id,
        state.task_type,
        state.title,
        state.phase,
        state.branch,
        state.worktree,
        state.base_branch,
        state.base_branch,
        state.base_commit
    ));
    prompt.push_str("\n## 任务产物\n\n");
    let mut found_artifact = false;
    for artifact in [
        "brief.md",
        "design.md",
        "test-plan.md",
        "product-review.md",
        "review.md",
        "release.md",
    ] {
        let path = store.task_dir.join(artifact);
        if path.is_file() {
            found_artifact = true;
            let content = fs::read_to_string(&path)
                .with_context(|| format!("读取任务产物失败: {}", path.display()))?;
            prompt.push_str(&format!("### {artifact}\n\n{content}\n\n"));
        }
    }
    let handoffs_dir = store.task_dir.join("handoffs");
    if let Some(latest) = latest_handoff(&handoffs_dir)? {
        found_artifact = true;
        let content = fs::read_to_string(&latest)
            .with_context(|| format!("读取交接文件失败: {}", latest.display()))?;
        prompt.push_str(&format!(
            "### 最近交接 {}\n\n{content}\n\n",
            latest
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("handoff")
        ));
    }
    if !found_artifact {
        prompt.push_str("当前暂无任务产物，请按角色职责完成本阶段输出。\n\n");
    }
    prompt.push_str(&crate::ui::evidence_section(store, config, &state.task_id));
    prompt.push_str("## 输出要求\n\n");
    prompt.push_str(&format!(
        "1. 按角色职责工作，只操作任务 worktree `{}`。\n2. 完成后将结构化交接写入 `docs/tasks/{}/handoffs/{role}.md`，格式参考 `agent-team/templates/handoff.md`。\n3. 不直接 push `main`/`dev` 等长期分支、不 force push、不合并主干、不输出任何密钥或凭证。\n4. 结论必须包含真实执行的命令与结果，不要声称未执行的检查已通过。\n",
        state.worktree, state.task_id
    ));
    Ok(prompt)
}

fn latest_handoff(dir: &Path) -> Result<Option<PathBuf>> {
    if !dir.is_dir() {
        return Ok(None);
    }
    let mut entries = Vec::new();
    for entry in
        fs::read_dir(dir).with_context(|| format!("读取交接目录失败: {}", dir.display()))?
    {
        let entry = entry.context("读取交接目录项失败")?;
        let path = entry.path();
        if path.is_file() {
            entries.push(path);
        }
    }
    entries.sort();
    Ok(entries.pop())
}

/// 使用指定工具适配器直接调用外部 CLI 执行一个角色会话。
pub fn run_tool(
    store: &TaskStore,
    state: &TaskState,
    config: &ConfigBundle,
    tool_name: &str,
    role: &str,
) -> Result<PathBuf> {
    let tool = config
        .tools
        .get(tool_name)
        .with_context(|| format!("未找到工具适配器: {tool_name}"))?;
    let worktree = git::resolve_worktree(&store.repo_root, &state.worktree);
    if !worktree.is_dir() {
        bail!("任务 worktree 不存在: {}", worktree.display());
    }
    let prompt = build_prompt(store, config, state, role)?;
    let timestamp = Utc::now().timestamp_millis();
    let prompt_file = store
        .task_dir
        .join("logs")
        .join(format!("prompt-{role}-{timestamp}.md"));
    let log_file = store
        .task_dir
        .join("logs")
        .join(format!("tool-{tool_name}-{role}-{timestamp}.log"));
    if let Some(parent) = prompt_file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&prompt_file, &prompt)
        .with_context(|| format!("写入角色提示词失败: {}", prompt_file.display()))?;
    let args = render_tool_args(tool, &prompt, role, state);
    eprintln!(
        "[run] tool={} role={} prompt={}",
        tool_name,
        role,
        prompt_file.display()
    );
    let result = run_logged_process(
        &tool.program,
        &args,
        &worktree,
        &tool.env,
        tool.timeout_seconds,
        &log_file,
    )
    .with_context(|| format!("启动工具 {tool_name} 失败"))?;
    let status = if result.success { "passed" } else { "failed" };
    store.append_event(&store.state_event(
        "tool_run",
        tool_name,
        serde_json::json!({
            "role": role,
            "tool": tool_name,
            "status": status,
            "exitCode": result.exit_code,
            "timedOut": result.timed_out,
            "durationMs": result.duration_ms,
            "command": format_command(&tool.program, &args),
            "promptFile": prompt_file.strip_prefix(&store.task_dir).unwrap_or(&prompt_file).to_string_lossy(),
            "log": log_file.strip_prefix(&store.task_dir).unwrap_or(&log_file).to_string_lossy(),
        }),
    ))?;
    if !result.success {
        bail!(
            "工具 {tool_name} 执行角色 {role} 失败（exit={:?}, timeout={}, log={}）",
            result.exit_code,
            result.timed_out,
            log_file.display()
        );
    }
    eprintln!(
        "[run] completed in {}ms, log={}",
        result.duration_ms,
        log_file.display()
    );
    Ok(log_file)
}

fn render_tool_args(tool: &ToolConfig, prompt: &str, role: &str, state: &TaskState) -> Vec<String> {
    tool.args
        .iter()
        .map(|arg| {
            arg.replace("{prompt}", prompt)
                .replace("{role}", role)
                .replace("{task_id}", &state.task_id)
                .replace("{worktree}", &state.worktree)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{build_prompt, render_tool_args};
    use crate::{config::ConfigBundle, state::TaskState};
    use std::{collections::BTreeMap, path::Path};

    fn repo_root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root")
    }

    #[test]
    fn renders_tool_args_with_prompt_placeholder() {
        let repo_root = repo_root();
        let config = ConfigBundle::load(repo_root).expect("load config");
        let tool = config.tools.get("codex").expect("codex tool");
        let state = TaskState {
            task_id: "feature-x".to_owned(),
            task_type: "feature".to_owned(),
            title: "X".to_owned(),
            phase: "intake".to_owned(),
            branch: "feat/x".to_owned(),
            worktree: "/tmp/wt".to_owned(),
            base_branch: "main".to_owned(),
            base_commit: "abc".to_owned(),
            created_at: "now".to_owned(),
            updated_at: "now".to_owned(),
            attempts: BTreeMap::new(),
            approvals: BTreeMap::new(),
            gates: BTreeMap::new(),
            github: Default::default(),
            history: Vec::new(),
        };
        let args = render_tool_args(tool, "PROMPT", "product", &state);
        assert!(args.iter().any(|arg| arg == "PROMPT"));
        assert_eq!(args.len(), tool.args.len());
    }

    #[test]
    fn build_prompt_includes_role_and_task_and_missing_artifacts_notice() {
        let repo_root = repo_root();
        let config = ConfigBundle::load(repo_root).expect("load config");
        let store = crate::state::TaskStore {
            repo_root: repo_root.to_path_buf(),
            task_dir: repo_root.join("docs/tasks/feature-not-exist"),
            id: "feature-not-exist".to_owned(),
        };
        let state = TaskState {
            task_id: "feature-not-exist".to_owned(),
            task_type: "feature".to_owned(),
            title: "Test".to_owned(),
            phase: "intake".to_owned(),
            branch: "feat/test".to_owned(),
            worktree: "/tmp/wt".to_owned(),
            base_branch: "main".to_owned(),
            base_commit: "abc".to_owned(),
            created_at: "now".to_owned(),
            updated_at: "now".to_owned(),
            attempts: BTreeMap::new(),
            approvals: BTreeMap::new(),
            gates: BTreeMap::new(),
            github: Default::default(),
            history: Vec::new(),
        };
        let prompt = build_prompt(&store, &config, &state, "product").expect("prompt");
        assert!(prompt.contains("Product"));
        assert!(prompt.contains("feature-not-exist"));
        assert!(prompt.contains("输出要求"));
    }

    #[test]
    fn build_prompt_injects_product_review_artifact() {
        let repo_root = repo_root();
        let config = ConfigBundle::load(repo_root).expect("load config");
        let task_dir =
            std::env::temp_dir().join(format!("teamctl-adapter-prompt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&task_dir).expect("create temp task dir");
        std::fs::write(
            task_dir.join("product-review.md"),
            "# 产品审核报告\n\n- 结论：**通过**\n",
        )
        .expect("write product review");
        let store = crate::state::TaskStore {
            repo_root: repo_root.to_path_buf(),
            task_dir: task_dir.clone(),
            id: "feature-test".to_owned(),
        };
        let state = TaskState {
            task_id: "feature-test".to_owned(),
            task_type: "feature".to_owned(),
            title: "Test".to_owned(),
            phase: "review".to_owned(),
            branch: "feat/test".to_owned(),
            worktree: "/tmp/wt".to_owned(),
            base_branch: "dev".to_owned(),
            base_commit: "abc".to_owned(),
            created_at: "now".to_owned(),
            updated_at: "now".to_owned(),
            attempts: BTreeMap::new(),
            approvals: BTreeMap::new(),
            gates: BTreeMap::new(),
            github: Default::default(),
            history: Vec::new(),
        };
        let prompt = build_prompt(&store, &config, &state, "reviewer").expect("prompt");
        let _ = std::fs::remove_dir_all(&task_dir);
        assert!(prompt.contains("### product-review.md"), "{prompt}");
        assert!(prompt.contains("结论：**通过**"), "{prompt}");
    }
}
