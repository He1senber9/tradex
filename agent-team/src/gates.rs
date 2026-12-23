//! 可执行质量门禁与结果校验。

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail};
use chrono::Utc;

use crate::{
    config::{ConfigBundle, StateConfig},
    git,
    process::{format_command, run_logged_process},
    state::{GateRecord, TaskState, TaskStore, now_string},
};

/// 合并显式门禁与 profile 门禁，保持去重后的稳定顺序。
pub fn resolve_gate_names(
    config: &ConfigBundle,
    explicit: &[String],
    profile: Option<&str>,
) -> Result<Vec<String>> {
    let mut names = Vec::new();
    let mut seen = BTreeSet::new();
    for name in explicit {
        if !config.gates.gates.contains_key(name) {
            bail!("门禁不存在: {name}");
        }
        if seen.insert(name.clone()) {
            names.push(name.clone());
        }
    }
    if let Some(profile) = profile {
        let profile_names = config
            .gates
            .profiles
            .get(profile)
            .with_context(|| format!("门禁 profile 不存在: {profile}"))?;
        for name in profile_names {
            if seen.insert(name.clone()) {
                names.push(name.clone());
            }
        }
    }
    Ok(names)
}

/// 返回指定状态要求执行的全部门禁名称。
pub fn state_gate_names(config: &ConfigBundle, state: &StateConfig) -> Result<Vec<String>> {
    resolve_gate_names(config, &state.gates, state.profile.as_deref())
}

/// 执行指定门禁并写回任务状态。
pub fn run_gates(
    store: &TaskStore,
    state: &mut TaskState,
    config: &ConfigBundle,
    gate_names: &[String],
) -> Result<Vec<GateRecord>> {
    if gate_names.is_empty() {
        bail!("没有指定要执行的门禁或 profile");
    }
    let worktree = git::resolve_worktree(&store.repo_root, &state.worktree);
    if !worktree.is_dir() {
        bail!("任务 worktree 不存在: {}", worktree.display());
    }
    let log_dir = store.task_dir.join("logs");
    std::fs::create_dir_all(&log_dir)
        .with_context(|| format!("创建日志目录失败: {}", log_dir.display()))?;

    let mut records = Vec::new();
    for gate_name in gate_names {
        let gate = config
            .gates
            .gates
            .get(gate_name)
            .with_context(|| format!("门禁不存在: {gate_name}"))?;
        let (git_head, fingerprint) = git::workspace_fingerprint(&worktree)?;
        let timestamp = Utc::now().timestamp_millis();
        let log_file = format!("logs/gate-{gate_name}-{timestamp}.log");
        let log_path = store.task_dir.join(&log_file);
        let result = run_logged_process(
            &gate.program,
            &gate.args,
            &worktree,
            &gate.env,
            gate.timeout_seconds,
            &log_path,
        )
        .with_context(|| format!("执行门禁 {gate_name} 失败"))?;
        let status = if result.success { "passed" } else { "failed" };
        let record = GateRecord {
            gate: gate_name.clone(),
            status: status.to_owned(),
            exit_code: result.exit_code,
            timed_out: result.timed_out,
            duration_ms: result.duration_ms,
            command: format_command(&gate.program, &gate.args),
            log: log_file,
            git_head,
            fingerprint,
            executed_at: now_string(),
        };
        eprintln!(
            "[gate] {gate_name}: {status} (exit={:?}, {}ms, log={})",
            record.exit_code, record.duration_ms, record.log
        );
        store.append_event(&store.state_event(
            "gate",
            "teamctl",
            serde_json::json!({
                "gate": gate_name,
                "status": status,
                "exitCode": record.exit_code,
                "durationMs": record.duration_ms,
                "log": record.log,
            }),
        ))?;
        state.gates.insert(gate_name.clone(), record.clone());
        records.push(record);
    }
    state.updated_at = now_string();
    store.save(state)?;
    Ok(records)
}

/// 校验状态要求的门禁是否已通过且对应当前工作区指纹。
pub fn verify_state_gates(
    state: &TaskState,
    state_config: &StateConfig,
    config: &ConfigBundle,
    worktree: &std::path::Path,
) -> Result<Vec<String>> {
    let mut errors = Vec::new();
    let names = match state_gate_names(config, state_config) {
        Ok(names) => names,
        Err(error) => return Ok(vec![format!("门禁配置错误: {error:#}")]),
    };
    if names.is_empty() {
        return Ok(errors);
    }
    let current = git::workspace_fingerprint(worktree);
    let (current_head, current_fingerprint) = match current {
        Ok(value) => value,
        Err(error) => return Ok(vec![format!("无法读取工作区指纹: {error:#}")]),
    };
    for name in names {
        let Some(record) = state.gates.get(&name) else {
            errors.push(format!("门禁 {name} 尚未执行"));
            continue;
        };
        if record.status != "passed" {
            errors.push(format!("门禁 {name} 未通过（status={}）", record.status));
        } else if record.git_head != current_head || record.fingerprint != current_fingerprint {
            errors.push(format!(
                "门禁 {name} 结果已过期，代码或工作区在通过后发生变化"
            ));
        }
    }
    Ok(errors)
}

#[cfg(test)]
mod tests {
    use super::resolve_gate_names;
    use crate::config::ConfigBundle;
    use std::path::Path;

    #[test]
    fn resolves_and_deduplicates_profile_gates() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        let config = ConfigBundle::load(repo_root).expect("load config");
        let names = resolve_gate_names(&config, &["format".to_owned()], Some("feature"))
            .expect("resolve gates");
        assert_eq!(names[0], "format");
        assert_eq!(names.iter().filter(|name| *name == "format").count(), 1);
        assert!(names.contains(&"clippy".to_owned()));
    }
}
