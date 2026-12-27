//! `teamctl` 命令行入口与参数解析。

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use anyhow::{Context, Result, bail};

use crate::{
    adapter,
    auto_pr::{self, AutoPrOptions},
    config::ConfigBundle,
    gates, git,
    github::{self, GhClient},
    requirement, review,
    state::TaskStore,
    task::{self, CreateTaskOptions},
    ui,
};

/// 执行命令行。
pub fn run() -> Result<()> {
    let parsed = Parsed::parse(std::env::args().skip(1).collect())?;
    if parsed.has_switch("help") || parsed.positionals.is_empty() {
        print_help();
        return Ok(());
    }
    let command = parsed.positionals[0].as_str();
    match command {
        "validate" => {
            parsed.reject_unknown(&[], &["json"])?;
            if parsed.positionals.len() != 1 {
                bail!("validate 不接受位置参数");
            }
            let config = load_config()?;
            config.validate()?;
            println!(
                "配置有效: {} 个状态, {} 个门禁, {} 个工具 [{}]",
                config.team.states.len(),
                config.gates.gates.len(),
                config.tools.len(),
                config.tools.keys().cloned().collect::<Vec<_>>().join(", ")
            );
            Ok(())
        }
        "task" => {
            let action = parsed
                .positionals
                .get(1)
                .context("缺少 task 子命令（new/status/next/advance/retry/approve）")?
                .as_str();
            match action {
                "new" => cmd_task_new(&parsed),
                "status" => cmd_task_status(&parsed),
                "next" => cmd_task_next(&parsed),
                "advance" => cmd_task_advance(&parsed),
                "retry" => cmd_task_retry(&parsed),
                "approve" => cmd_task_approve(&parsed),
                _ => bail!("未知 task 子命令: {action}"),
            }
        }
        "gate" => {
            let action = parsed
                .positionals
                .get(1)
                .context("缺少 gate 子命令（run）")?
                .as_str();
            match action {
                "run" => cmd_gate_run(&parsed),
                _ => bail!("未知 gate 子命令: {action}"),
            }
        }
        "run" => cmd_run(&parsed),
        "github" => {
            let action = parsed
                .positionals
                .get(1)
                .context("缺少 github 子命令（sync）")?
                .as_str();
            match action {
                "sync" => cmd_github_sync(&parsed),
                _ => bail!("未知 github 子命令: {action}"),
            }
        }
        "review" => {
            let action = parsed
                .positionals
                .get(1)
                .context("缺少 review 子命令（pr）")?
                .as_str();
            match action {
                "pr" => cmd_review_pr(&parsed),
                _ => bail!("未知 review 子命令: {action}"),
            }
        }
        "pr" => {
            let action = parsed
                .positionals
                .get(1)
                .context("缺少 pr 子命令（auto）")?
                .as_str();
            match action {
                "auto" => cmd_pr_auto(&parsed),
                _ => bail!("未知 pr 子命令: {action}"),
            }
        }
        "requirement" => {
            let action = parsed
                .positionals
                .get(1)
                .context("缺少 requirement 子命令（check）")?
                .as_str();
            match action {
                "check" => cmd_requirement_check(&parsed),
                _ => bail!("未知 requirement 子命令: {action}"),
            }
        }
        "ui" => {
            let action = parsed
                .positionals
                .get(1)
                .context("缺少 ui 子命令（capture）")?
                .as_str();
            match action {
                "capture" => cmd_ui_capture(&parsed),
                _ => bail!("未知 ui 子命令: {action}"),
            }
        }
        "agents" => {
            let action = parsed
                .positionals
                .get(1)
                .context("缺少 agents 子命令（list/assign）")?
                .as_str();
            match action {
                "list" => cmd_agents_list(&parsed),
                "assign" => cmd_agents_assign(&parsed),
                _ => bail!("未知 agents 子命令: {action}"),
            }
        }
        _ => bail!("未知命令: {command}（使用 --help 查看用法）"),
    }
}

fn load_config() -> Result<ConfigBundle> {
    let repo_root = git::repo_root_from_cwd()?;
    let config = ConfigBundle::load(&repo_root)?;
    config.validate()?;
    Ok(config)
}

fn require_id(parsed: &Parsed, index: usize) -> Result<&str> {
    parsed
        .positionals
        .get(index)
        .map(String::as_str)
        .with_context(|| format!("缺少任务 ID（位置参数 {index}）"))
}

fn cmd_task_new(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["type", "title", "id", "branch", "base", "worktree"], &[])?;
    if parsed.positionals.len() != 2 {
        bail!(
            "用法: teamctl task new --type <type> --title <title> [--id <id>] [--branch <branch>] [--base <branch>] [--worktree <path>]"
        );
    }
    let task_type = parsed.require("type")?;
    let title = parsed.require("title")?;
    let config = load_config()?;
    let id = parsed.option("id");
    let branch = parsed.option("branch");
    let base = parsed.option("base");
    let worktree = parsed.option("worktree").map(PathBuf::from);
    let (state, store) = task::create_task(
        &config.repo_root,
        &config,
        CreateTaskOptions {
            task_type: &task_type,
            title: &title,
            id: id.as_deref(),
            branch: branch.as_deref(),
            base: base.as_deref(),
            worktree: worktree.as_deref(),
        },
    )?;
    println!("任务已创建: {}", state.task_id);
    println!("  branch: {}", state.branch);
    println!("  worktree: {}", state.worktree);
    println!("  task dir: {}", store.task_dir.display());
    println!("下一步:");
    println!("  cd \"{}\"", state.worktree);
    println!("  teamctl task next {}", state.task_id);
    Ok(())
}

fn cmd_task_status(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&[], &["json"])?;
    if parsed.positionals.len() != 3 {
        bail!("用法: teamctl task status <id> [--json]");
    }
    let id = require_id(parsed, 2)?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let state = store.load()?;
    if parsed.has_switch("json") {
        println!("{}", serde_json::to_string_pretty(&state)?);
        return Ok(());
    }
    let state_config = config
        .team
        .states
        .get(&state.phase)
        .with_context(|| format!("未知状态: {}", state.phase))?;
    println!(
        "任务: {} [{}] {}",
        state.task_id, state.task_type, state.title
    );
    println!("阶段: {}（owner: {}）", state.phase, state_config.owner);
    println!("分支: {}", state.branch);
    println!("worktree: {}", state.worktree);
    if !state.approvals.is_empty() {
        println!("审批:");
        for (name, approval) in &state.approvals {
            println!("  - {name}: {} @ {}", approval.by, approval.approved_at);
        }
    }
    if !state.gates.is_empty() {
        println!("门禁:");
        for (name, record) in &state.gates {
            println!(
                "  - {name}: {} (exit={:?}, log={})",
                record.status, record.exit_code, record.log
            );
        }
    }
    if state.github.issue_number.is_some() || state.github.pr_number.is_some() {
        println!(
            "GitHub: issue={:?}, pr={:?}",
            state.github.issue_url, state.github.pr_url
        );
    }
    Ok(())
}

fn cmd_task_next(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&[], &["json"])?;
    if parsed.positionals.len() != 3 {
        bail!("用法: teamctl task next <id> [--json]");
    }
    let id = require_id(parsed, 2)?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let state = store.load()?;
    let state_config = config
        .team
        .states
        .get(&state.phase)
        .with_context(|| format!("未知状态: {}", state.phase))?;
    let terminal = state_config.terminal;
    if parsed.has_switch("json") {
        let payload = serde_json::json!({
            "taskId": state.task_id,
            "phase": state.phase,
            "owner": state_config.owner,
            "next": state_config.next,
            "terminal": terminal,
            "requiredArtifacts": state_config.required_artifacts,
            "gates": state_config.gates,
            "profile": state_config.profile,
            "approval": state_config.approval,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    println!("当前阶段: {}（owner: {}）", state.phase, state_config.owner);
    if terminal {
        println!("任务已处于终止状态，无需继续推进。");
        return Ok(());
    }
    if let Some(next) = &state_config.next {
        let next_owner = config
            .team
            .states
            .get(next)
            .map(|value| value.owner.as_str())
            .unwrap_or("unknown");
        println!("下一状态: {next}（owner: {next_owner}）");
    }
    if !state_config.required_artifacts.is_empty() {
        println!("必需产物: {}", state_config.required_artifacts.join(", "));
    }
    let gate_names = gates::state_gate_names(&config, state_config)?;
    if !gate_names.is_empty() {
        println!("必需门禁: {}", gate_names.join(", "));
    }
    if let Some(approval) = &state_config.approval {
        println!("需要审批: {approval}");
    }
    println!("建议操作:");
    println!(
        "  teamctl run {} --tool opencode --role {}",
        state.task_id, state_config.owner
    );
    if !gate_names.is_empty() {
        println!("  teamctl gate run {}", state.task_id);
    }
    if let Some(approval) = &state_config.approval {
        println!(
            "  teamctl task approve {} --gate {approval} --by <name>",
            state.task_id
        );
    }
    println!("  teamctl task advance {}", state.task_id);
    Ok(())
}

fn cmd_task_advance(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["to"], &[])?;
    if parsed.positionals.len() != 3 {
        bail!("用法: teamctl task advance <id> [--to <state>]");
    }
    let id = require_id(parsed, 2)?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let state = {
        let _lock = store.lock()?;
        task::advance_task(&store, &config, parsed.option("to").as_deref())?
    };
    let owner = config
        .team
        .states
        .get(&state.phase)
        .map(|value| value.owner.as_str())
        .unwrap_or("unknown");
    println!(
        "状态已推进: {} -> {}（owner: {owner}）",
        state.task_id, state.phase
    );
    let terminal = config
        .team
        .states
        .get(&state.phase)
        .is_some_and(|value| value.terminal);
    if terminal && config.team.github.auto_pr_on_complete {
        let synced = github::sync_github(&store, &config, true).map_err(|error| {
            error.context(format!(
                "流程已到达终止状态，但自动创建 PR 失败；修复 GitHub/gh 环境后执行 `teamctl github sync {} --pr`",
                state.task_id
            ))
        })?;
        if let Some(url) = &synced.github.issue_url {
            println!("Issue 已同步: {url}");
        }
        if let Some(url) = &synced.github.pr_url {
            println!("PR 已创建: {url}");
        }
    }
    Ok(())
}

fn cmd_task_retry(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["reason"], &[])?;
    if parsed.positionals.len() != 3 {
        bail!("用法: teamctl task retry <id> [--reason <text>]");
    }
    let id = require_id(parsed, 2)?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let _lock = store.lock()?;
    let state = task::retry_task(&store, &config, parsed.option("reason").as_deref())?;
    println!(
        "已退回状态: {} -> {}（attempts: {:?}）",
        id, state.phase, state.attempts
    );
    Ok(())
}

fn cmd_task_approve(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["gate", "by", "note"], &[])?;
    if parsed.positionals.len() != 3 {
        bail!("用法: teamctl task approve <id> --gate <name> --by <name> [--note <text>]");
    }
    let id = require_id(parsed, 2)?;
    let gate = parsed.require("gate")?;
    let by = parsed.require("by")?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let _lock = store.lock()?;
    let state = task::approve_task(
        &store,
        &config,
        &gate,
        &by,
        parsed.option("note").as_deref(),
    )?;
    println!("审批已记录: {} -> {}（by {}）", state.task_id, gate, by);
    Ok(())
}

fn cmd_gate_run(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["gate", "profile"], &[])?;
    if parsed.positionals.len() != 3 {
        bail!("用法: teamctl gate run <id> [--gate <name>] [--profile <name>]");
    }
    let id = require_id(parsed, 2)?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let _lock = store.lock()?;
    let mut state = store.load()?;
    let gate_names = match (parsed.option("gate"), parsed.option("profile")) {
        (Some(gate), None) => gates::resolve_gate_names(&config, &[gate], None)?,
        (None, Some(profile)) => gates::resolve_gate_names(&config, &[], Some(&profile))?,
        (Some(gate), Some(profile)) => gates::resolve_gate_names(&config, &[gate], Some(&profile))?,
        (None, None) => {
            let state_config = config
                .team
                .states
                .get(&state.phase)
                .with_context(|| format!("未知状态: {}", state.phase))?;
            gates::state_gate_names(&config, state_config)?
        }
    };
    let records = gates::run_gates(&store, &mut state, &config, &gate_names)?;
    let failed: Vec<_> = records
        .iter()
        .filter(|record| record.status != "passed")
        .map(|record| record.gate.clone())
        .collect();
    if !failed.is_empty() {
        bail!("门禁未通过: {}", failed.join(", "));
    }
    println!("门禁全部通过: {}", gate_names.join(", "));
    Ok(())
}

fn cmd_run(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["tool", "role"], &[])?;
    if parsed.positionals.len() != 2 {
        bail!("用法: teamctl run <id> --tool <opencode|codex> --role <role>");
    }
    let id = require_id(parsed, 1)?;
    let tool = parsed.require("tool")?;
    let role = parsed.require("role")?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let state = store.load()?;
    adapter::run_tool(&store, &state, &config, &tool, &role)?;
    Ok(())
}

fn cmd_review_pr(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["tool", "agent", "task"], &[])?;
    if parsed.positionals.len() != 3 {
        bail!(
            "用法: teamctl review pr <number> --tool <opencode|codex> [--agent <id|name>] [--task <id>]"
        );
    }
    let pr_raw = parsed.positionals.get(2).context("缺少 PR 编号")?;
    let pr_number: u64 = pr_raw
        .parse()
        .with_context(|| format!("非法 PR 编号: {pr_raw}"))?;
    let tool = parsed.require("tool")?;
    let agent = parsed.option("agent");
    let task = parsed.option("task");
    let config = load_config()?;
    let outcome = review::run_pr_review(
        &config.repo_root,
        &config,
        pr_number,
        &tool,
        agent.as_deref(),
        task.as_deref(),
        true,
    )?;
    println!(
        "PR #{} 评审完成: event={} githubEvent={}，摘要: {}",
        pr_number, outcome.event, outcome.github_event, outcome.summary
    );
    if let Some(error) = &outcome.github_error {
        println!("GitHub 评审提交失败（本地 findings 已保留，可继续自动修复）: {error}");
    }
    println!("评审产物: {}", outcome.artifact_dir.display());
    if !outcome.issues.is_empty() {
        println!("已创建跟踪 Issue:");
        for issue in &outcome.issues {
            println!(
                "  #{} [{}] -> {} (`{}`, assigned_to={}) {}",
                issue.number,
                issue.severity,
                issue.agent_name,
                issue.agent_id,
                issue.assigned_to.as_deref().unwrap_or("未配置"),
                issue.url
            );
        }
    }
    Ok(())
}

fn cmd_pr_auto(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["pr", "tool", "agent", "rounds"], &["all", "no-merge"])?;
    if parsed.positionals.len() != 2 {
        bail!(
            "用法: teamctl pr auto --tool <opencode|codex> (--pr <number> | --all) [--agent <id|name>] [--rounds <n>] [--no-merge]"
        );
    }
    let config = load_config()?;
    let tool = parsed.require("tool")?;
    let reviewer_agent = parsed.option("agent");
    let max_rounds = match parsed.option("rounds") {
        Some(raw) => Some(
            raw.parse::<u32>()
                .with_context(|| format!("非法 --rounds: {raw}"))?,
        ),
        None => None,
    };
    let all = parsed.has_switch("all");
    let pr_option = parsed.option("pr");
    if all && pr_option.is_some() {
        bail!("--all 与 --pr 不能同时使用");
    }
    if !all && pr_option.is_none() {
        bail!("必须指定 --pr <number> 或 --all");
    }
    let pr_numbers = if all {
        let client = GhClient::from_env();
        client.list_open_prs(&config.repo_root)?
    } else {
        let raw = pr_option.context("缺少 --pr")?;
        vec![
            raw.parse::<u64>()
                .with_context(|| format!("非法 PR 编号: {raw}"))?,
        ]
    };
    if pr_numbers.is_empty() {
        println!("没有打开的 PR 需要处理");
        return Ok(());
    }
    let allow_merge = config.team.auto_merge.enabled && !parsed.has_switch("no-merge");
    let options = AutoPrOptions {
        tool,
        reviewer_agent,
        max_rounds,
        allow_merge,
    };
    let mut failed = 0usize;
    for pr_number in pr_numbers {
        match auto_pr::run_auto_pr(&config.repo_root, &config, pr_number, &options) {
            Ok(outcome) => println!(
                "PR #{}: status={} rounds={} {}",
                outcome.pr_number, outcome.status, outcome.rounds, outcome.message
            ),
            Err(error) => {
                failed += 1;
                eprintln!("PR #{pr_number} 自动处理失败: {error:#}");
            }
        }
    }
    if failed > 0 {
        bail!("{failed} 个 PR 自动处理失败，需要人工检查");
    }
    Ok(())
}

fn cmd_requirement_check(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&[], &[])?;
    if parsed.positionals.len() != 3 {
        bail!("用法: teamctl requirement check <task-id>");
    }
    let id = require_id(parsed, 2)?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let brief_path = store.artifact_path("brief.md")?;
    let check = requirement::check_brief_file(&brief_path)?;
    if check.valid {
        println!("需求文档符合规范: {} ({})", store.id, brief_path.display());
        Ok(())
    } else {
        bail!(
            "需求文档不符合规范（{}）:\n- {}",
            brief_path.display(),
            check.issues.join("\n- ")
        )
    }
}

fn cmd_ui_capture(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["sizes", "pages", "out"], &[])?;
    if parsed.positionals.len() != 3 {
        bail!(
            "用法: teamctl ui capture <task-id> [--sizes 960x760,1280x800,1440x900] [--pages market,market-loading,market-error,account,account-login,account-dialog,strategy,strategy-template] [--out docs/tasks/<task-id>/ui]"
        );
    }
    let id = require_id(parsed, 2)?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let _lock = store.lock()?;
    let mut state = store.load()?;
    let options = ui::UiCaptureOptions {
        sizes: parsed.option("sizes"),
        pages: parsed.option("pages"),
        out: parsed.option("out").map(PathBuf::from),
    };
    let partial = options.sizes.is_some() || options.pages.is_some();
    let summary = ui::capture(&store, &mut state, &config, &options)?;
    println!(
        "UI 证据已生成: {}（{} 张截图，ui-aesthetic 通过）",
        summary.out_dir.display(),
        summary.shots
    );
    println!(
        "  manifest: {}",
        summary.out_dir.join("manifest.json").display()
    );
    println!("  日志: {}", summary.out_dir.join("run.log").display());
    if partial {
        println!(
            "  注意: 当前为 --sizes/--pages 局部捕获，仅用于本地调试；product_review -> review 推进需要不带筛选参数的完整默认矩阵。"
        );
    }
    Ok(())
}

fn cmd_agents_list(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&[], &["json"])?;
    if parsed.positionals.len() != 2 {
        bail!("用法: teamctl agents list [--json]");
    }
    let config = load_config()?;
    if parsed.has_switch("json") {
        println!("{}", serde_json::to_string_pretty(&config.agents)?);
        return Ok(());
    }
    println!("具名 Agent 列表:");
    for agent in &config.agents.agents {
        let login = agent.github_login.as_deref().unwrap_or("-");
        let areas = if agent.areas.is_empty() {
            "-".to_owned()
        } else {
            agent.areas.join(", ")
        };
        println!(
            "  - {} ({}) role={} github={} areas=[{}]",
            agent.id, agent.name, agent.role, login, areas
        );
    }
    println!(
        "Issue 路由: default={} severities=[{}]",
        config.agents.issue_routing.default_agent,
        config.agents.issue_routing.issue_severities.join(", ")
    );
    Ok(())
}

fn cmd_agents_assign(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&["agent"], &[])?;
    if parsed.positionals.len() != 3 {
        bail!("用法: teamctl agents assign <issue-number> --agent <id|name>");
    }
    let issue_raw = parsed.positionals.get(2).context("缺少 Issue 编号")?;
    let issue_number: u64 = issue_raw
        .parse()
        .with_context(|| format!("非法 Issue 编号: {issue_raw}"))?;
    let agent_key = parsed.require("agent")?;
    let config = load_config()?;
    let agent = config
        .agents
        .find(&agent_key)
        .with_context(|| format!("未找到具名 Agent: {agent_key}"))?;
    let login = agent.github_login.as_deref().with_context(|| {
        format!(
            "Agent {} ({}) 未配置 github_login，无法指派 GitHub Issue",
            agent.id, agent.name
        )
    })?;
    GhClient::from_env().assign_issue(&config.repo_root, &issue_number.to_string(), login)?;
    println!(
        "Issue #{} 已指派给 {} (`{}`, GitHub: {})",
        issue_number, agent.name, agent.id, login
    );
    Ok(())
}

fn cmd_github_sync(parsed: &Parsed) -> Result<()> {
    parsed.reject_unknown(&[], &["pr"])?;
    if parsed.positionals.len() != 3 {
        bail!("用法: teamctl github sync <id> [--pr]");
    }
    let id = require_id(parsed, 2)?;
    let config = load_config()?;
    let store = TaskStore::open(&config.repo_root, id)?;
    let state = github::sync_github(&store, &config, parsed.has_switch("pr"))?;
    if let Some(url) = &state.github.issue_url {
        println!("Issue 已同步: {url}");
    }
    if let Some(url) = &state.github.pr_url {
        println!("PR 已创建: {url}");
    }
    Ok(())
}

fn print_help() {
    println!(
        "teamctl - 工具中立的 Agent Team 控制平面\n\n\
用法:\n  teamctl validate\n  teamctl task new --type <type> --title <title> [--id <id>] [--branch <branch>] [--base <branch>] [--worktree <path>]\n  teamctl task status <id> [--json]\n  teamctl task next <id> [--json]\n  teamctl task advance <id> [--to <state>]\n  teamctl task retry <id> [--reason <text>]\n  teamctl task approve <id> --gate <name> --by <name> [--note <text>]\n  teamctl gate run <id> [--gate <name>] [--profile <name>]\n  teamctl run <id> --tool <opencode|codex> --role <role>\n  teamctl github sync <id> [--pr]\n  teamctl review pr <number> --tool <opencode|codex> [--agent <id|name>] [--task <id>]\n  teamctl pr auto --tool <opencode|codex> (--pr <number> | --all) [--agent <id|name>] [--rounds <n>] [--no-merge]\n  teamctl ui capture <task-id> [--sizes <list>] [--pages <list>] [--out docs/tasks/<task-id>/ui]\n  teamctl requirement check <task-id>\n  teamctl agents list [--json]\n  teamctl agents assign <issue-number> --agent <id|name>\n\n任务状态保存在 docs/tasks/<id>/state.json，配置位于 agent-team/config/。"
    );
}

struct Parsed {
    positionals: Vec<String>,
    options: BTreeMap<String, String>,
    switches: BTreeSet<String>,
}

impl Parsed {
    fn parse(args: Vec<String>) -> Result<Self> {
        const SWITCHES: &[&str] = &["json", "help", "all", "no-merge"];
        let mut positionals = Vec::new();
        let mut options = BTreeMap::new();
        let mut switches = BTreeSet::new();
        let mut iterator = args.into_iter().peekable();
        while let Some(token) = iterator.next() {
            if token == "-h" || token == "--help" {
                switches.insert("help".to_owned());
                continue;
            }
            if let Some(raw) = token.strip_prefix("--") {
                let (name, value) = match raw.split_once('=') {
                    Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
                    None => (raw.to_owned(), None),
                };
                if name.is_empty() {
                    bail!("非法空选项");
                }
                if name == "pr" {
                    // `github sync --pr` 是布尔开关；`pr auto --pr 123` 是数字选项。
                    let numeric_value = match value {
                        Some(value) => Some(value),
                        None => iterator
                            .peek()
                            .filter(|next| !next.starts_with('-') && next.parse::<u64>().is_ok())
                            .cloned()
                            .map(|_| iterator.next().expect("peeked value")),
                    };
                    if let Some(value) = numeric_value {
                        options.insert(name, value);
                    } else {
                        switches.insert(name);
                    }
                    continue;
                }
                if SWITCHES.contains(&name.as_str()) {
                    if let Some(value) = value {
                        match value.as_str() {
                            "true" => {
                                switches.insert(name);
                            }
                            "false" => {}
                            other => bail!("开关 --{name} 不支持值 {other}"),
                        }
                    } else {
                        switches.insert(name);
                    }
                } else {
                    let value = match value {
                        Some(value) => value,
                        None => iterator
                            .next()
                            .with_context(|| format!("选项 --{name} 缺少值"))?,
                    };
                    if options.insert(name.clone(), value).is_some() {
                        bail!("选项 --{name} 重复");
                    }
                }
            } else {
                positionals.push(token);
            }
        }
        Ok(Self {
            positionals,
            options,
            switches,
        })
    }

    fn has_switch(&self, name: &str) -> bool {
        self.switches.contains(name)
    }

    fn option(&self, name: &str) -> Option<String> {
        self.options.get(name).cloned()
    }

    fn require(&self, name: &str) -> Result<String> {
        self.option(name)
            .with_context(|| format!("缺少必需选项 --{name}"))
    }

    fn reject_unknown(&self, allowed_options: &[&str], allowed_switches: &[&str]) -> Result<()> {
        for name in self.options.keys() {
            if !allowed_options.contains(&name.as_str()) {
                bail!("未知选项: --{name}");
            }
        }
        for name in &self.switches {
            if !allowed_switches.contains(&name.as_str()) && name != "help" {
                bail!("未知开关: --{name}");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Parsed;

    #[test]
    fn parses_options_switches_and_positionals() {
        let parsed = Parsed::parse(vec![
            "task".to_owned(),
            "new".to_owned(),
            "--type".to_owned(),
            "feature".to_owned(),
            "--title=Hello".to_owned(),
            "--json".to_owned(),
        ])
        .expect("parse");
        assert_eq!(parsed.positionals, vec!["task", "new"]);
        assert_eq!(parsed.option("type").as_deref(), Some("feature"));
        assert_eq!(parsed.option("title").as_deref(), Some("Hello"));
        assert!(parsed.has_switch("json"));
    }

    #[test]
    fn rejects_missing_option_value() {
        assert!(Parsed::parse(vec!["--title".to_owned()]).is_err());
    }
}
