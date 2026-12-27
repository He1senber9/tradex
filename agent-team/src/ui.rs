//! 无头产品 UI 捕获、审美指标证据与 `product_review` 证据校验。
//!
//! `teamctl ui capture <task-id>` 在任务 worktree 内执行 `trade-app` 的无头
//! 快照 harness，把 PNG 截图、`manifest.json` 与运行日志写入
//! `docs/tasks/<task-id>/ui/`，并把 `ui-aesthetic` 门禁结果记入 `state.gates`。
//! `product_review` 阶段推进前会校验 `product-review.md` 是否引用了本次
//! 证据（截图文件名与窗口尺寸）。

use std::{fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde_json::Value;

use crate::{
    config::ConfigBundle,
    git,
    process::{format_command, run_logged_process},
    state::{GateRecord, TaskState, TaskStore, now_string},
};

/// `ui capture` 的执行选项。
#[derive(Debug, Clone, Default)]
pub struct UiCaptureOptions {
    /// 窗口尺寸列表（如 `960x760,1280x800,1440x900`）。
    pub sizes: Option<String>,
    /// 场景列表（如 `market,account,strategy`）。
    pub pages: Option<String>,
    /// 产物目录覆盖；默认 `docs/tasks/<task-id>/ui`。
    pub out: Option<PathBuf>,
}

/// 捕获结果摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiCaptureSummary {
    /// 是否通过（manifest `pass == true`）。
    pub passed: bool,
    /// 截图数量。
    pub shots: usize,
    /// 产物目录。
    pub out_dir: PathBuf,
    /// 失败摘要行。
    pub failures: Vec<String>,
}

/// 门禁记录名。
pub const UI_GATE_NAME: &str = "ui-aesthetic";

/// 执行无头 UI 捕获并记录 `ui-aesthetic` 门禁。
pub fn capture(
    store: &TaskStore,
    state: &mut TaskState,
    _config: &ConfigBundle,
    options: &UiCaptureOptions,
) -> Result<UiCaptureSummary> {
    let worktree = git::resolve_worktree(&store.repo_root, &state.worktree);
    if !worktree.is_dir() {
        bail!("任务 worktree 不存在: {}", worktree.display());
    }
    let out_dir = options
        .out
        .clone()
        .unwrap_or_else(|| store.task_dir.join("ui"));
    fs::create_dir_all(&out_dir)
        .with_context(|| format!("创建 UI 产物目录失败: {}", out_dir.display()))?;
    let out_dir = out_dir
        .canonicalize()
        .with_context(|| format!("解析 UI 产物目录失败: {}", out_dir.display()))?;
    let log_path = out_dir.join("run.log");

    let args = vec![
        "test".to_owned(),
        "-p".to_owned(),
        "trade-app".to_owned(),
        "ui_aesthetic_gate".to_owned(),
        "--".to_owned(),
        "--nocapture".to_owned(),
    ];
    let mut env = std::collections::BTreeMap::new();
    env.insert("TRADE_APP_UI_OUT".to_owned(), out_dir.display().to_string());
    env.insert("TRADE_APP_UI_TASK_ID".to_owned(), state.task_id.clone());
    // 隔离用户本地配置，避免无头捕获读写真实主题偏好或凭证。
    env.insert(
        "TRADEX_CONFIG_DIR".to_owned(),
        out_dir.join(".config").display().to_string(),
    );
    if let Some(sizes) = &options.sizes {
        env.insert("TRADE_APP_UI_SIZES".to_owned(), sizes.clone());
    }
    if let Some(pages) = &options.pages {
        env.insert("TRADE_APP_UI_PAGES".to_owned(), pages.clone());
    }

    let (git_head, fingerprint) = git::workspace_fingerprint(&worktree)?;
    let result = run_logged_process("cargo", &args, &worktree, &env, Some(1800), &log_path)
        .context("执行 trade-app 无头 UI 快照测试失败")?;

    let manifest_path = out_dir.join("manifest.json");
    let manifest = fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let (passed, shots, failures) = summarize_manifest(manifest.as_ref(), &result);
    let status = if passed && result.success {
        "passed"
    } else {
        "failed"
    };

    let relative_log = log_path
        .strip_prefix(&store.task_dir)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| log_path.display().to_string());
    let record = GateRecord {
        gate: UI_GATE_NAME.to_owned(),
        status: status.to_owned(),
        exit_code: result.exit_code,
        timed_out: result.timed_out,
        duration_ms: result.duration_ms,
        command: format_command("cargo", &args),
        log: relative_log,
        git_head,
        fingerprint,
        executed_at: now_string(),
    };
    state.gates.insert(UI_GATE_NAME.to_owned(), record);
    state.updated_at = now_string();
    store.save(state)?;
    store.append_event(&store.state_event(
        "ui_capture",
        "teamctl",
        serde_json::json!({
            "gate": UI_GATE_NAME,
            "status": status,
            "shots": shots,
            "out": out_dir.display().to_string(),
            "failures": failures.len(),
            "at": Utc::now().to_rfc3339(),
        }),
    ))?;

    let summary = UiCaptureSummary {
        passed: passed && result.success,
        shots,
        out_dir: out_dir.clone(),
        failures,
    };
    if !summary.passed {
        let detail = if summary.failures.is_empty() {
            "未生成 manifest.json 或测试进程未通过，请查看 run.log".to_owned()
        } else {
            summary.failures.join("\n")
        };
        bail!(
            "ui-aesthetic 未通过（产物目录 {}，日志 {}）：\n{}",
            out_dir.display(),
            log_path.display(),
            detail
        );
    }
    Ok(summary)
}

/// 解析 manifest，返回 `(是否通过, 截图数量, 失败摘要)`。
pub fn summarize_manifest(
    manifest: Option<&Value>,
    result: &crate::process::ProcessResult,
) -> (bool, usize, Vec<String>) {
    let Some(manifest) = manifest else {
        return (
            false,
            0,
            vec!["缺少 ui/manifest.json（无头快照未产出结果）".to_owned()],
        );
    };
    let shots = manifest
        .get("shots")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let pass = manifest
        .get("pass")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut failures: Vec<String> = manifest
        .get("failures")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if let Some(shot_list) = manifest.get("shots").and_then(Value::as_array) {
        for shot in shot_list {
            let page = shot.get("page").and_then(Value::as_str).unwrap_or("");
            let theme = shot.get("theme").and_then(Value::as_str).unwrap_or("");
            let Some(violations) = shot
                .get("metrics")
                .and_then(|metrics| metrics.get("violations"))
                .and_then(Value::as_array)
            else {
                continue;
            };
            for violation in violations {
                if violation.get("severity").and_then(Value::as_str) != Some("P1") {
                    continue;
                }
                failures.push(format!(
                    "[{page}][{theme}] {} {}: {}",
                    violation.get("kind").and_then(Value::as_str).unwrap_or(""),
                    violation
                        .get("element")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    violation
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                ));
            }
        }
    }
    if !result.success && failures.is_empty() {
        failures.push(format!(
            "无头快照测试进程失败（exit={:?}, timed_out={}）",
            result.exit_code, result.timed_out
        ));
    }
    (pass && result.success && shots > 0, shots, failures)
}

/// 列出 `ui/` 目录下的截图文件名（稳定排序）。
pub fn ui_screenshots(store: &TaskStore) -> Result<Vec<String>> {
    let dir = store.task_dir.join("ui");
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in
        fs::read_dir(&dir).with_context(|| format!("读取 UI 证据目录失败: {}", dir.display()))?
    {
        let entry = entry.context("读取 UI 证据目录项失败")?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) == Some("png")
            && let Some(name) = path.file_name().and_then(|value| value.to_str())
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

/// 校验 `product_review` 阶段的产品审核报告是否引用了可复核的无头 UI 证据。
///
/// 要求：
/// 1. `state.gates["ui-aesthetic"]` 已执行且通过；
/// 2. `ui/` 下存在 PNG 截图，且报告中至少引用了一个真实截图文件名；
/// 3. 报告包含窗口尺寸标记（如 `960×760` 或 `960x760`）。
pub fn verify_product_review_evidence(
    store: &TaskStore,
    state: &TaskState,
    report: &str,
) -> Result<Vec<String>> {
    let mut errors = Vec::new();
    match state.gates.get(UI_GATE_NAME) {
        Some(record) if record.status == "passed" => {}
        Some(record) => errors.push(format!(
            "UI 证据门禁 {UI_GATE_NAME} 未通过（status={}），修复后执行 teamctl ui capture {}",
            record.status, state.task_id
        )),
        None => errors.push(format!(
            "缺少无头 UI 证据：请执行 teamctl ui capture {} 后再评审",
            state.task_id
        )),
    }
    let screenshots = ui_screenshots(store)?;
    if screenshots.is_empty() {
        errors.push(format!(
            "docs/tasks/{}/ui/ 下没有截图，请执行 teamctl ui capture {}",
            state.task_id, state.task_id
        ));
    } else if !screenshots
        .iter()
        .any(|name| report.contains(name.as_str()))
    {
        errors.push(format!(
            "product-review.md 未引用任何真实截图文件名（可用：{}）",
            screenshots
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    // 窗口尺寸必须由报告正文明确记录，不能仅隐含在截图文件名里。
    let mut report_body = report.to_owned();
    for name in &screenshots {
        report_body = report_body.replace(name.as_str(), "");
    }
    let has_window_size = ["×", "x", "X"].iter().any(|separator| {
        report_body.contains(&format!("960{separator}760"))
            || report_body.contains(&format!("1280{separator}800"))
            || report_body.contains(&format!("1440{separator}900"))
    });
    if !has_window_size {
        errors.push(
            "product-review.md 未记录验证窗口尺寸（至少 960×760 与一个更大窗口，如 1280x800 / 1440x900）"
                .to_owned(),
        );
    }
    Ok(errors)
}

/// 生成注入角色 prompt 的 UI 证据清单，以及审美评分表摘要。
pub fn evidence_section(store: &TaskStore, config: &ConfigBundle, task_id: &str) -> String {
    let mut section = String::new();
    section.push_str("\n## UI 证据（无头捕获）\n\n");
    let ui_dir = store.task_dir.join("ui");
    let screenshots = ui_screenshots(store).unwrap_or_default();
    if screenshots.is_empty() {
        section.push_str(&format!(
            "尚未生成无头 UI 证据。请执行 `teamctl ui capture {task_id}` 后再评审界面。\n\n"
        ));
    } else {
        section.push_str(&format!(
            "产物目录：`{}`（以下路径可直接读取；如模型支持图片输入，请逐一查看截图，否则按评分表降级为指标 + 人工抽检并如实记录）\n\n",
            ui_dir.display()
        ));
        for name in &screenshots {
            section.push_str(&format!("- `{}`\n", ui_dir.join(name).display()));
        }
        for extra in ["manifest.json", "run.log"] {
            let path = ui_dir.join(extra);
            if path.is_file() {
                section.push_str(&format!("- `{}`\n", path.display()));
            }
        }
        section.push('\n');
    }
    if let Some(rubric) = &config.ui_rubric {
        section.push_str("### 审美评分表摘要（agent-team/config/ui-rubric.yaml）\n\n");
        section.push_str(&rubric.summary());
        section.push('\n');
    }
    section
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::ProcessResult;
    use crate::state::GateRecord;
    use serde_json::json;
    use std::path::Path;

    fn ok_process() -> ProcessResult {
        ProcessResult {
            success: true,
            exit_code: Some(0),
            timed_out: false,
            duration_ms: 10,
        }
    }

    fn failed_process() -> ProcessResult {
        ProcessResult {
            success: false,
            exit_code: Some(101),
            timed_out: false,
            duration_ms: 10,
        }
    }

    fn temp_store(name: &str) -> TaskStore {
        let root = std::env::temp_dir().join(format!(
            "teamctl-ui-{name}-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let task_dir = root.join("docs/tasks/feature-ui");
        fs::create_dir_all(task_dir.join("ui")).expect("create task dir");
        TaskStore {
            repo_root: root,
            task_dir,
            id: "feature-ui".to_owned(),
        }
    }

    fn passed_record() -> GateRecord {
        GateRecord {
            gate: UI_GATE_NAME.to_owned(),
            status: "passed".to_owned(),
            exit_code: Some(0),
            timed_out: false,
            duration_ms: 5,
            command: "cargo test -p trade-app ui_aesthetic_gate".to_owned(),
            log: "ui/run.log".to_owned(),
            git_head: "abc".to_owned(),
            fingerprint: "def".to_owned(),
            executed_at: "now".to_owned(),
        }
    }

    #[test]
    fn summarizes_manifest_pass_and_p1_failures() {
        let manifest = json!({
            "pass": true,
            "shots": [{ "page": "market", "theme": "dark", "metrics": { "violations": [] } }],
            "failures": []
        });
        let (pass, shots, failures) = summarize_manifest(Some(&manifest), &ok_process());
        assert!(pass);
        assert_eq!(shots, 1);
        assert!(failures.is_empty());

        let failing = json!({
            "pass": false,
            "shots": [{
                "page": "market",
                "theme": "light",
                "metrics": { "violations": [
                    { "kind": "contrast", "severity": "P1", "element": "light: foreground/panel", "message": "2.1:1" },
                    { "kind": "grid", "severity": "P2", "element": "button", "message": "off grid" }
                ] }
            }],
            "failures": ["存在阻断级(P1)审美指标违规"]
        });
        let (pass, shots, failures) = summarize_manifest(Some(&failing), &failed_process());
        assert!(!pass);
        assert_eq!(shots, 1);
        assert_eq!(
            failures.len(),
            2,
            "manifest failure + one P1 violation: {failures:#?}"
        );
        assert!(failures.iter().any(|line| line.contains("contrast")));
        assert!(!failures.iter().any(|line| line.contains("grid")));
    }

    #[test]
    fn rejects_missing_manifest_and_empty_shots() {
        let (pass, shots, failures) = summarize_manifest(None, &failed_process());
        assert!(!pass);
        assert_eq!(shots, 0);
        assert!(failures.iter().any(|line| line.contains("manifest.json")));

        let empty = json!({ "pass": true, "shots": [], "failures": [] });
        let (pass, _, _) = summarize_manifest(Some(&empty), &ok_process());
        assert!(!pass, "no shots must not pass");
    }

    #[test]
    fn product_review_requires_gate_screenshot_reference_and_window_size() {
        let store = temp_store("evidence");
        fs::write(store.task_dir.join("ui/market-dark-960x760.png"), b"png")
            .expect("write screenshot");
        let mut state: TaskState = serde_json::from_value(json!({
            "taskId": "feature-ui",
            "type": "feature",
            "title": "t",
            "phase": "product_review",
            "branch": "feat/ui",
            "worktree": "/tmp/wt",
            "baseBranch": "dev",
            "baseCommit": "abc",
            "createdAt": "now",
            "updatedAt": "now"
        }))
        .expect("state");

        let report = "结论：通过\n- 证据：ui/market-dark-960x760.png（960x760）\n";
        // 缺 gate 记录
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("teamctl ui capture"));

        state.gates.insert(UI_GATE_NAME.to_owned(), passed_record());
        assert!(
            verify_product_review_evidence(&store, &state, report)
                .expect("verify")
                .is_empty()
        );

        // 缺截图引用
        let errors = verify_product_review_evidence(&store, &state, "结论：通过\n960x760\n")
            .expect("verify");
        assert!(errors.iter().any(|error| error.contains("截图文件名")));

        // 缺窗口尺寸
        let errors = verify_product_review_evidence(
            &store,
            &state,
            "结论：通过\nui/market-dark-960x760.png\n",
        )
        .expect("verify");
        assert!(errors.iter().any(|error| error.contains("窗口尺寸")));

        // 门禁未通过
        let mut failed_state = state.clone();
        let mut record = passed_record();
        record.status = "failed".to_owned();
        failed_state.gates.insert(UI_GATE_NAME.to_owned(), record);
        let errors = verify_product_review_evidence(&store, &failed_state, report).expect("verify");
        assert!(errors.iter().any(|error| error.contains("未通过")));

        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn evidence_section_lists_artifacts_and_rubric() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        let config = ConfigBundle::load(root).expect("load config");
        let store = temp_store("prompt");
        fs::write(store.task_dir.join("ui/market-dark-960x760.png"), b"png")
            .expect("write screenshot");
        fs::write(store.task_dir.join("ui/manifest.json"), b"{}").expect("write manifest");
        let section = evidence_section(&store, &config, "feature-ui");
        assert!(section.contains("market-dark-960x760.png"));
        assert!(section.contains("manifest.json"));
        assert!(section.contains("审美评分表"));
        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn evidence_section_guides_capture_when_missing() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        let config = ConfigBundle::load(root).expect("load config");
        let store = temp_store("prompt-missing");
        let section = evidence_section(&store, &config, "feature-ui");
        assert!(section.contains("teamctl ui capture feature-ui"));
        let _ = fs::remove_dir_all(&store.repo_root);
    }
}
