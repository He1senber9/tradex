//! 无头产品 UI 捕获、审美指标证据与 `product_review` 证据校验。
//!
//! `teamctl ui capture <task-id>` 在任务 worktree 内执行 `trade-app` 的无头
//! 快照 harness，把 PNG 截图、`manifest.json` 与运行日志写入
//! `docs/tasks/<task-id>/ui/`，并把 `ui-aesthetic` 门禁结果记入 `state.gates`。
//! `product_review` 阶段推进前会校验 `product-review.md` 是否引用了本次
//! 完整证据（默认页面 × 主题 × 窗口矩阵、截图文件、报告引用与窗口尺寸）。

use std::{
    fs,
    path::{Path, PathBuf},
};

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
    /// 是否通过（进程成功且共享 manifest 判定通过）。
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

/// 产品评审必须覆盖的默认页面场景（与 `trade-app/src/ui_snapshot.rs` 的
/// `DEFAULT_SCENARIOS` 保持一致）。
const REQUIRED_UI_PAGES: &[&str] = &[
    "market",
    "market-loading",
    "market-error",
    "account",
    "account-login",
    "account-dialog",
    "strategy",
    "strategy-template",
];

/// 产品评审必须覆盖的主题。
const REQUIRED_UI_THEMES: &[&str] = &["dark", "light"];

/// 产品评审必须覆盖的窗口尺寸（宽、高）。
const REQUIRED_UI_SIZES: &[(u32, u32)] = &[(960, 760), (1280, 800), (1440, 900)];

fn ui_dir(store: &TaskStore) -> PathBuf {
    store.task_dir.join("ui")
}

/// 解析并校验 UI 产物目录：默认且仅支持任务证据目录 `docs/tasks/<id>/ui`。
fn resolve_ui_out_dir(store: &TaskStore, requested: Option<&Path>) -> Result<PathBuf> {
    let default_dir = ui_dir(store);
    fs::create_dir_all(&default_dir)
        .with_context(|| format!("创建 UI 产物目录失败: {}", default_dir.display()))?;
    let default_dir = default_dir
        .canonicalize()
        .with_context(|| format!("解析 UI 产物目录失败: {}", default_dir.display()))?;
    let Some(requested) = requested else {
        return Ok(default_dir);
    };
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        store.repo_root.join(requested)
    };
    fs::create_dir_all(&candidate)
        .with_context(|| format!("创建 UI 产物目录失败: {}", candidate.display()))?;
    let candidate = candidate
        .canonicalize()
        .with_context(|| format!("解析 UI 产物目录失败: {}", candidate.display()))?;
    if candidate != default_dir {
        bail!(
            "ui capture --out 必须指向任务 UI 证据目录 {}（当前: {}）；product_review 证据校验只读取该目录",
            default_dir.display(),
            candidate.display()
        );
    }
    Ok(default_dir)
}

/// 清空 UI 产物目录中的旧截图、manifest、日志与隔离配置。
fn clear_ui_artifacts(dir: &Path) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in
        fs::read_dir(dir).with_context(|| format!("读取旧 UI 产物目录失败: {}", dir.display()))?
    {
        let entry = entry.context("读取旧 UI 产物目录项失败")?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .with_context(|| format!("读取旧 UI 产物元数据失败: {}", path.display()))?;
        if metadata.is_dir() {
            fs::remove_dir_all(&path)
                .with_context(|| format!("清理旧 UI 产物目录失败: {}", path.display()))?;
        } else {
            fs::remove_file(&path)
                .with_context(|| format!("清理旧 UI 产物文件失败: {}", path.display()))?;
        }
    }
    Ok(())
}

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
    let out_dir = resolve_ui_out_dir(store, options.out.as_deref())?;
    // 捕获前清理旧产物，避免缩小 --pages/--sizes 矩阵后旧截图被 product-review 误引用。
    clear_ui_artifacts(&out_dir)?;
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

    let result = run_logged_process("cargo", &args, &worktree, &env, Some(1800), &log_path)
        .context("执行 trade-app 无头 UI 快照测试失败")?;

    let manifest_path = out_dir.join("manifest.json");
    let mut manifest = fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let (passed, shots, failures) = summarize_manifest(manifest.as_ref(), &result);
    let status = if passed && result.success {
        "passed"
    } else {
        "failed"
    };
    // 产物写入并忽略后，基于最终工作区重新计算指纹，确保门禁记录与当前证据一致。
    let (git_head, fingerprint) = git::workspace_fingerprint(&worktree)?;
    let content_fingerprint = git::worktree_content_fingerprint(&worktree)?;
    let captured_at = now_string();
    if let Some(value) = manifest.as_mut()
        && let Some(object) = value.as_object_mut()
    {
        object.insert(
            "capture".to_owned(),
            serde_json::json!({
                "gitHead": git_head,
                "fingerprint": fingerprint,
                "contentFingerprint": content_fingerprint,
                "capturedAt": captured_at,
            }),
        );
        fs::write(
            &manifest_path,
            serde_json::to_string_pretty(value).context("序列化带捕获指纹的 UI manifest 失败")?,
        )
        .with_context(|| {
            format!(
                "写入捕获指纹到 UI manifest 失败: {}",
                manifest_path.display()
            )
        })?;
    }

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
    let audit = audit_manifest(manifest);
    let passed = audit.passed();
    let shots = audit.shots;
    let mut failures = audit.failures;
    if !result.success && failures.is_empty() {
        failures.push(format!(
            "无头快照测试进程失败（exit={:?}, timed_out={}）",
            result.exit_code, result.timed_out
        ));
    }
    (passed && result.success, shots, failures)
}

#[derive(Debug)]
struct ManifestAudit {
    pass_flag: bool,
    shots: usize,
    failures: Vec<String>,
}

impl ManifestAudit {
    /// 共享的 manifest 通过判定：不能只信任顶层 `pass`，还要独立检查
    /// `failures`、每个 shot 的 P1 违规与 `metrics.blocking`。
    fn passed(&self) -> bool {
        self.pass_flag && self.shots > 0 && self.failures.is_empty()
    }
}

fn audit_manifest(manifest: &Value) -> ManifestAudit {
    let shots = manifest
        .get("shots")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let pass_flag = manifest
        .get("pass")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut failures = Vec::new();
    match manifest.get("failures") {
        Some(Value::Array(items)) if items.is_empty() => {}
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(line) = item.as_str() {
                    failures.push(line.to_owned());
                } else {
                    failures.push("manifest.failures 包含非字符串项".to_owned());
                }
            }
        }
        Some(_) => failures.push("manifest.failures 不是数组".to_owned()),
        None => failures.push("manifest.failures 缺失".to_owned()),
    }
    if let Some(shot_list) = manifest.get("shots").and_then(Value::as_array) {
        for shot in shot_list {
            let page = shot.get("page").and_then(Value::as_str).unwrap_or("");
            let theme = shot.get("theme").and_then(Value::as_str).unwrap_or("");
            let metrics = shot.get("metrics");
            let violations = metrics
                .and_then(|metrics| metrics.get("violations"))
                .and_then(Value::as_array);
            let mut has_p1 = false;
            if let Some(violations) = violations {
                for violation in violations {
                    if violation.get("severity").and_then(Value::as_str) != Some("P1") {
                        continue;
                    }
                    has_p1 = true;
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
            match metrics
                .and_then(|metrics| metrics.get("blocking"))
                .and_then(Value::as_bool)
            {
                Some(false) => {}
                Some(true) if !has_p1 => {
                    failures.push(format!("[{page}][{theme}] metrics.blocking 为 true"));
                }
                Some(true) => {}
                _ => failures.push(format!(
                    "[{page}][{theme}] metrics.blocking 缺失或不是布尔值"
                )),
            }
        }
    }
    ManifestAudit {
        pass_flag,
        shots,
        failures,
    }
}

/// 读取当前 `ui/manifest.json`；缺失返回 `None`。
fn read_manifest(store: &TaskStore) -> Result<Option<Value>> {
    let path = ui_dir(store).join("manifest.json");
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path)
        .with_context(|| format!("读取 UI manifest 失败: {}", path.display()))?;
    let manifest = serde_json::from_str::<Value>(&text)
        .with_context(|| format!("解析 UI manifest 失败: {}", path.display()))?;
    Ok(Some(manifest))
}

fn manifest_shot_screenshot(shot: &Value) -> Option<&str> {
    shot.get("screenshot")
        .and_then(Value::as_str)
        .filter(|name| name.ends_with(".png") && !name.contains(['/', '\\']))
}

fn manifest_shot_window(shot: &Value) -> Option<(f64, f64)> {
    let window = shot.get("window")?;
    Some((
        window.get("width")?.as_f64()?,
        window.get("height")?.as_f64()?,
    ))
}

fn manifest_screenshot_names(manifest: &Value) -> Vec<String> {
    let mut names: Vec<String> = manifest
        .get("shots")
        .and_then(Value::as_array)
        .map(|shots| {
            shots
                .iter()
                .filter_map(manifest_shot_screenshot)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names.dedup();
    names
}

/// 校验 manifest 实际包含默认页面 × 深浅主题 × 三档窗口的完整矩阵，且每个
/// 必需画幅都有对应命名与存在的截图文件。局部 `--sizes/--pages` 捕获缺少必需
/// 画幅时必须拒绝推进产品评审。
fn verify_manifest_matrix(manifest: &Value, ui_dir: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(shots) = manifest.get("shots").and_then(Value::as_array) else {
        errors.push(
            "当前 ui/manifest.json 缺少 shots 数组，请使用完整默认矩阵重新执行 teamctl ui capture"
                .to_owned(),
        );
        return errors;
    };
    if shots.is_empty() {
        errors.push(
            "当前 ui/manifest.json 未列出任何截图，请使用完整默认矩阵重新执行 teamctl ui capture"
                .to_owned(),
        );
        return errors;
    }

    let mut missing_shots = Vec::new();
    let mut invalid_files = Vec::new();
    for page in REQUIRED_UI_PAGES {
        for theme in REQUIRED_UI_THEMES {
            for &(width, height) in REQUIRED_UI_SIZES {
                let label = format!("{page}-{theme}-{width}x{height}");
                let matching = shots.iter().find(|shot| {
                    shot.get("page").and_then(Value::as_str) == Some(*page)
                        && shot.get("theme").and_then(Value::as_str) == Some(*theme)
                        && manifest_shot_window(shot).is_some_and(|(w, h)| {
                            (w - f64::from(width)).abs() < 0.01
                                && (h - f64::from(height)).abs() < 0.01
                        })
                });
                let Some(shot) = matching else {
                    missing_shots.push(label);
                    continue;
                };
                let Some(name) = manifest_shot_screenshot(shot) else {
                    invalid_files.push(format!("{label}（缺少有效 screenshot 文件名）"));
                    continue;
                };
                let expected = format!("{label}.png");
                if name != expected {
                    invalid_files.push(format!(
                        "{label}（manifest 记录为 {name}，期望 {expected}）"
                    ));
                    continue;
                }
                if !ui_dir.join(name).is_file() {
                    invalid_files.push(format!("{label}（截图文件 {name} 缺失）"));
                }
            }
        }
    }
    if !missing_shots.is_empty() {
        errors.push(format!(
            "当前 ui/manifest.json 缺少必需的页面/主题/窗口画幅（必须使用不带 --sizes/--pages 的完整默认矩阵捕获，局部捕获不能推进产品评审）: {}",
            missing_shots.join(", ")
        ));
    }
    if !invalid_files.is_empty() {
        errors.push(format!(
            "当前 ui/manifest.json 必需画幅对应的截图文件缺失或无效: {}，请重新执行 teamctl ui capture",
            invalid_files.join(", ")
        ));
    }
    errors
}

fn scan_ui_pngs(store: &TaskStore) -> Result<Vec<String>> {
    let dir = ui_dir(store);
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

/// 列出当前 UI 证据截图文件名（优先当前 `manifest.json` 清单，稳定排序）。
pub fn ui_screenshots(store: &TaskStore) -> Result<Vec<String>> {
    if let Some(manifest) = read_manifest(store)? {
        let names = manifest_screenshot_names(&manifest);
        if !names.is_empty() {
            return Ok(names);
        }
    }
    scan_ui_pngs(store)
}

/// `ui/manifest.json` 中由 `teamctl ui capture` 写入的捕获指纹元数据。
struct ManifestCapture {
    git_head: String,
    fingerprint: String,
    content_fingerprint: String,
}

fn manifest_capture(manifest: &Value) -> Option<ManifestCapture> {
    let capture = manifest.get("capture")?.as_object()?;
    let field = |name: &str| {
        capture
            .get(name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    Some(ManifestCapture {
        git_head: field("gitHead")?,
        fingerprint: field("fingerprint")?,
        content_fingerprint: field("contentFingerprint")?,
    })
}

/// 校验 `product_review` 阶段的产品审核报告是否引用了可复核的无头 UI 证据。
///
/// 要求：
/// 1. `state.gates["ui-aesthetic"]` 已执行、通过且绑定到当前证据捕获（记录指纹与当前
///    worktree 一致，或与该 manifest 捕获元数据一致）；普通 `teamctl gate run` 刷新门禁
///    记录不能绕过 manifest 指纹校验；
/// 2. 存在当前 `ui/manifest.json` 且共享 manifest 判定通过（`pass == true`、顶层
///    `failures` 为空、每个 shot 无 P1 且 `metrics.blocking == false`），其 `capture`
///    元数据存在且捕获内容指纹与当前任务 worktree 一致（代码或工作区内容变化后旧
///    manifest/截图失效）；
/// 3. manifest 实际包含全部必需页面（含加载态、应用登录弹窗、策略模板空态等）、
///    深/浅主题与 960×760 / 1280×800 / 1440×900 三档窗口，且对应截图文件存在；
/// 4. 截图清单与文件来自该 manifest，且报告引用其中至少一个存在的截图文件名；
/// 5. 报告包含 960×760 与至少一个更大窗口尺寸（1280×800 / 1440×900）。
pub fn verify_product_review_evidence(
    store: &TaskStore,
    state: &TaskState,
    report: &str,
) -> Result<Vec<String>> {
    let mut errors = Vec::new();
    let worktree = git::resolve_worktree(&store.repo_root, &state.worktree);
    let current_workspace = git::workspace_fingerprint(&worktree);
    let current_content = git::worktree_content_fingerprint(&worktree);

    let ui_dir = ui_dir(store);
    let mut screenshot_names = Vec::new();
    let mut manifest_capture_metadata = None;
    match read_manifest(store) {
        Ok(Some(manifest)) => {
            let audit = audit_manifest(&manifest);
            if !audit.passed() {
                if !audit.pass_flag {
                    errors.push(format!(
                        "当前 ui/manifest.json 未标记通过（pass != true），请重新执行 teamctl ui capture {}",
                        state.task_id
                    ));
                }
                if !audit.failures.is_empty() {
                    errors.push(format!(
                        "当前 ui/manifest.json 未通过独立失败校验（存在 failures、P1 违规或 blocking），请重新执行 teamctl ui capture {}: {}",
                        state.task_id,
                        audit.failures.join("; ")
                    ));
                }
            }
            match manifest_capture(&manifest) {
                Some(capture) => {
                    match &current_content {
                        Ok(content_fingerprint)
                            if capture.content_fingerprint == *content_fingerprint => {}
                        Ok(content_fingerprint) => errors.push(format!(
                            "当前 ui/manifest.json 捕获指纹已过期（manifest 内容指纹 {}，当前 {}），代码或工作区内容已变化，请重新执行 teamctl ui capture {}",
                            capture.content_fingerprint, content_fingerprint, state.task_id
                        )),
                        Err(error) => errors.push(format!(
                            "无法读取任务 worktree（{}）当前内容指纹以校验 ui/manifest.json: {error:#}",
                            worktree.display()
                        )),
                    }
                    manifest_capture_metadata = Some(capture);
                }
                None => errors.push(format!(
                    "当前 ui/manifest.json 缺少 ui capture 捕获指纹元数据（capture.gitHead/fingerprint/contentFingerprint），无法证明证据对应当前代码，请重新执行 teamctl ui capture {}",
                    state.task_id
                )),
            }
            screenshot_names = manifest_screenshot_names(&manifest);
            if screenshot_names.is_empty() {
                errors.push(format!(
                    "当前 ui/manifest.json 未列出任何截图，请重新执行 teamctl ui capture {}",
                    state.task_id
                ));
            } else {
                let missing: Vec<&str> = screenshot_names
                    .iter()
                    .filter(|name| !ui_dir.join(name.as_str()).is_file())
                    .map(String::as_str)
                    .collect();
                if !missing.is_empty() {
                    errors.push(format!(
                        "当前 ui/manifest.json 列出的截图文件缺失: {}，请重新执行 teamctl ui capture {}",
                        missing.join(", "),
                        state.task_id
                    ));
                }
                let present: Vec<&str> = screenshot_names
                    .iter()
                    .filter(|name| ui_dir.join(name.as_str()).is_file())
                    .map(String::as_str)
                    .collect();
                if !present.is_empty() && !present.iter().any(|name| report.contains(name)) {
                    errors.push(format!(
                        "product-review.md 未引用当前 manifest 中的真实截图文件名（可用：{}）",
                        present
                            .iter()
                            .take(3)
                            .copied()
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
            errors.extend(verify_manifest_matrix(&manifest, &ui_dir));
        }
        Ok(None) => errors.push(format!(
            "缺少当前 UI 证据清单 docs/tasks/{}/ui/manifest.json，请执行 teamctl ui capture {}",
            state.task_id, state.task_id
        )),
        Err(error) => errors.push(format!("无法读取当前 UI 证据清单: {error:#}")),
    }

    match state.gates.get(UI_GATE_NAME) {
        Some(record) if record.status == "passed" => match &current_workspace {
            Ok((current_head, current_fingerprint)) => {
                let matches_current =
                    record.git_head == *current_head && record.fingerprint == *current_fingerprint;
                // 允许证据捕获后发生同内容提交（HEAD 变化但文件内容未变）：
                // 此时门禁记录仍与 manifest 捕获元数据一致，且 manifest 内容指纹已校验为当前内容。
                let matches_capture = manifest_capture_metadata.as_ref().is_some_and(|capture| {
                    capture.git_head == record.git_head
                        && capture.fingerprint == record.fingerprint
                        && current_content
                            .as_ref()
                            .is_ok_and(|current| capture.content_fingerprint == *current)
                });
                if !matches_current && !matches_capture {
                    errors.push(format!(
                        "UI 证据门禁 {UI_GATE_NAME} 已过期（记录 HEAD {}，当前 HEAD {}），代码或工作区在通过后发生变化，请重新执行 teamctl ui capture {}",
                        record.git_head, current_head, state.task_id
                    ));
                }
            }
            Err(error) => errors.push(format!(
                "无法读取任务 worktree（{}）当前指纹以校验 {UI_GATE_NAME} 门禁: {error:#}",
                worktree.display()
            )),
        },
        Some(record) => errors.push(format!(
            "UI 证据门禁 {UI_GATE_NAME} 未通过（status={}），修复后执行 teamctl ui capture {}",
            record.status, state.task_id
        )),
        None => errors.push(format!(
            "缺少无头 UI 证据：请执行 teamctl ui capture {} 后再评审",
            state.task_id
        )),
    }

    // 窗口尺寸必须由报告正文明确记录，不能仅隐含在截图文件名里。
    let mut report_body = report.to_owned();
    let mut names_for_stripping = scan_ui_pngs(store)?;
    names_for_stripping.extend(screenshot_names);
    for name in &names_for_stripping {
        report_body = report_body.replace(name.as_str(), "");
    }
    let has_size = |width: &str, height: &str| {
        ["×", "x", "X"]
            .iter()
            .any(|separator| report_body.contains(&format!("{width}{separator}{height}")))
    };
    let has_minimum = has_size("960", "760");
    let has_larger = has_size("1280", "800") || has_size("1440", "900");
    if !has_minimum || !has_larger {
        errors.push(
            "product-review.md 未记录验证窗口尺寸（必须包含 960×760 以及至少一个更大窗口 1280x800 / 1440x900）"
                .to_owned(),
        );
    }
    Ok(errors)
}

/// 生成注入角色 prompt 的 UI 证据清单，以及审美评分表摘要。
pub fn evidence_section(store: &TaskStore, config: &ConfigBundle, task_id: &str) -> String {
    let mut section = String::new();
    section.push_str("\n## UI 证据（无头捕获）\n\n");
    let ui_dir = ui_dir(store);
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

    fn passed_record(git_head: &str, fingerprint: &str) -> GateRecord {
        GateRecord {
            gate: UI_GATE_NAME.to_owned(),
            status: "passed".to_owned(),
            exit_code: Some(0),
            timed_out: false,
            duration_ms: 5,
            command: "cargo test -p trade-app ui_aesthetic_gate".to_owned(),
            log: "ui/run.log".to_owned(),
            git_head: git_head.to_owned(),
            fingerprint: fingerprint.to_owned(),
            executed_at: "now".to_owned(),
        }
    }

    fn init_git_fixture(store: &TaskStore) -> (String, String) {
        let root = &store.repo_root;
        fs::write(root.join(".gitignore"), "docs/tasks/*/ui/\n").expect("write gitignore");
        crate::git::run_git(root, &["init", "-q"]).expect("git init");
        crate::git::run_git(root, &["config", "user.email", "teamctl@example.com"])
            .expect("git config email");
        crate::git::run_git(root, &["config", "user.name", "teamctl test"])
            .expect("git config name");
        crate::git::run_git(root, &["add", ".gitignore"]).expect("git add");
        crate::git::run_git(root, &["commit", "-q", "-m", "init"]).expect("git commit");
        crate::git::workspace_fingerprint(root).expect("fingerprint")
    }

    fn required_shot_specs() -> Vec<(&'static str, &'static str, u32, u32)> {
        let mut specs = Vec::new();
        for page in REQUIRED_UI_PAGES {
            for theme in REQUIRED_UI_THEMES {
                for &(width, height) in REQUIRED_UI_SIZES {
                    specs.push((*page, *theme, width, height));
                }
            }
        }
        specs
    }

    fn write_full_matrix_pngs(store: &TaskStore) -> Vec<Value> {
        let ui_dir = store.task_dir.join("ui");
        fs::create_dir_all(&ui_dir).expect("create ui dir");
        required_shot_specs()
            .into_iter()
            .map(|(page, theme, width, height)| {
                let name = format!("{page}-{theme}-{width}x{height}.png");
                fs::write(ui_dir.join(&name), b"png").expect("write screenshot");
                json!({
                    "page": page,
                    "theme": theme,
                    "window": { "width": width, "height": height, "scale": 1.0 },
                    "screenshot": name,
                    "metrics": { "blocking": false, "violations": [] },
                })
            })
            .collect()
    }

    fn write_manifest_shots_with_capture(
        store: &TaskStore,
        shots: Vec<Value>,
        git_head: &str,
        fingerprint: &str,
        content_fingerprint: &str,
    ) {
        let manifest = json!({
            "taskId": store.id,
            "pass": true,
            "shots": shots,
            "failures": [],
            "capture": {
                "gitHead": git_head,
                "fingerprint": fingerprint,
                "contentFingerprint": content_fingerprint,
                "capturedAt": "now",
            },
        });
        fs::write(
            store.task_dir.join("ui/manifest.json"),
            serde_json::to_string_pretty(&manifest).expect("serialize manifest"),
        )
        .expect("write manifest");
    }

    fn write_full_manifest_with_capture(
        store: &TaskStore,
        git_head: &str,
        fingerprint: &str,
        content_fingerprint: &str,
    ) {
        let shots = write_full_matrix_pngs(store);
        write_manifest_shots_with_capture(store, shots, git_head, fingerprint, content_fingerprint);
    }

    fn write_full_manifest(store: &TaskStore) {
        let (git_head, fingerprint) =
            crate::git::workspace_fingerprint(&store.repo_root).expect("workspace fingerprint");
        let content_fingerprint = crate::git::worktree_content_fingerprint(&store.repo_root)
            .expect("content fingerprint");
        write_full_manifest_with_capture(store, &git_head, &fingerprint, &content_fingerprint);
    }

    fn evidence_fixture(name: &str) -> (TaskStore, TaskState) {
        let store = temp_store(name);
        let (git_head, fingerprint) = init_git_fixture(&store);
        write_full_manifest(&store);
        let mut state: TaskState = serde_json::from_value(json!({
            "taskId": "feature-ui",
            "type": "feature",
            "title": "t",
            "phase": "product_review",
            "branch": "feat/ui",
            "worktree": store.repo_root.to_string_lossy(),
            "baseBranch": "dev",
            "baseCommit": "abc",
            "createdAt": "now",
            "updatedAt": "now"
        }))
        .expect("state");
        state.gates.insert(
            UI_GATE_NAME.to_owned(),
            passed_record(&git_head, &fingerprint),
        );
        (store, state)
    }

    #[test]
    fn summarizes_manifest_pass_and_p1_failures() {
        let manifest = json!({
            "pass": true,
            "shots": [{ "page": "market", "theme": "dark", "metrics": { "blocking": false, "violations": [] } }],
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
                ], "blocking": true }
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

        let contradictory_failures = json!({
            "pass": true,
            "shots": [{
                "page": "market",
                "theme": "dark",
                "metrics": { "blocking": false, "violations": [] }
            }],
            "failures": ["manifest 仍声明失败"]
        });
        let (pass, _, failures) = summarize_manifest(Some(&contradictory_failures), &ok_process());
        assert!(!pass, "pass=true 与顶层 failures 不能同时通过");
        assert!(
            failures
                .iter()
                .any(|line| line.contains("manifest 仍声明失败"))
        );

        let contradictory_p1 = json!({
            "pass": true,
            "shots": [{
                "page": "account",
                "theme": "light",
                "metrics": {
                    "blocking": true,
                    "violations": [{
                        "kind": "contrast",
                        "severity": "P1",
                        "element": "account: text",
                        "message": "2.0:1"
                    }]
                }
            }],
            "failures": []
        });
        let (pass, _, failures) = summarize_manifest(Some(&contradictory_p1), &ok_process());
        assert!(!pass, "pass=true 与 P1/blocking 不能同时通过");
        assert!(failures.iter().any(|line| line.contains("contrast")));

        let contradictory_blocking = json!({
            "pass": true,
            "shots": [{
                "page": "strategy",
                "theme": "dark",
                "metrics": { "blocking": true, "violations": [] }
            }],
            "failures": []
        });
        let (pass, _, failures) = summarize_manifest(Some(&contradictory_blocking), &ok_process());
        assert!(!pass, "pass=true 与 metrics.blocking=true 不能同时通过");
        assert!(failures.iter().any(|line| line.contains("blocking")));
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
    fn product_review_requires_fresh_gate_manifest_and_screenshot_reference() {
        let (store, mut state) = evidence_fixture("evidence");
        let report = "结论：通过\n- 证据：ui/market-dark-960x760.png（960x760、1280x800）\n";

        // 缺 gate 记录
        let record = state
            .gates
            .remove(UI_GATE_NAME)
            .expect("fixture gate record");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert!(errors[0].contains("teamctl ui capture"));

        state.gates.insert(UI_GATE_NAME.to_owned(), record.clone());
        assert!(
            verify_product_review_evidence(&store, &state, report)
                .expect("verify")
                .is_empty()
        );

        // 门禁记录 HEAD 过期
        let mut stale_head = state.clone();
        stale_head
            .gates
            .get_mut(UI_GATE_NAME)
            .expect("record")
            .git_head = "old-head".to_owned();
        let errors = verify_product_review_evidence(&store, &stale_head, report).expect("verify");
        assert!(
            errors.iter().any(|error| error.contains("已过期")),
            "{errors:#?}"
        );

        // 门禁记录工作区指纹过期
        let mut stale_fingerprint = state.clone();
        stale_fingerprint
            .gates
            .get_mut(UI_GATE_NAME)
            .expect("record")
            .fingerprint = "old-fingerprint".to_owned();
        let errors =
            verify_product_review_evidence(&store, &stale_fingerprint, report).expect("verify");
        assert!(
            errors.iter().any(|error| error.contains("已过期")),
            "{errors:#?}"
        );

        // 当前 worktree 代码变化后，即使 gate 记录格式完整也必须失效
        let original_gitignore =
            fs::read_to_string(store.repo_root.join(".gitignore")).expect("read gitignore");
        fs::write(
            store.repo_root.join(".gitignore"),
            "docs/tasks/*/ui/\n# changed\n",
        )
        .expect("modify tracked file");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(
            errors.iter().any(|error| error.contains("已过期")),
            "{errors:#?}"
        );
        fs::write(store.repo_root.join(".gitignore"), original_gitignore)
            .expect("restore gitignore");

        // 缺截图引用
        let errors = verify_product_review_evidence(&store, &state, "结论：通过\n960x760\n")
            .expect("verify");
        assert!(errors.iter().any(|error| error.contains("截图文件名")));

        // 旧 PNG 不在当前 manifest 清单中，不能作为引用证据
        fs::write(store.task_dir.join("ui/stale-dark-960x760.png"), b"png")
            .expect("write stale screenshot");
        let errors = verify_product_review_evidence(
            &store,
            &state,
            "结论：通过\nui/stale-dark-960x760.png（960x760、1280x800）\n",
        )
        .expect("verify");
        assert!(errors.iter().any(|error| error.contains("截图文件名")));
        fs::remove_file(store.task_dir.join("ui/stale-dark-960x760.png"))
            .expect("remove stale screenshot");

        // 缺窗口尺寸
        let errors = verify_product_review_evidence(
            &store,
            &state,
            "结论：通过\nui/market-dark-960x760.png\n",
        )
        .expect("verify");
        assert!(errors.iter().any(|error| error.contains("窗口尺寸")));

        // 缺少当前 manifest
        fs::remove_file(store.task_dir.join("ui/manifest.json")).expect("remove manifest");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(errors.iter().any(|error| error.contains("manifest.json")));
        write_full_manifest(&store);

        // 门禁未通过
        let mut failed_state = state.clone();
        failed_state
            .gates
            .get_mut(UI_GATE_NAME)
            .expect("record")
            .status = "failed".to_owned();
        let errors = verify_product_review_evidence(&store, &failed_state, report).expect("verify");
        assert!(errors.iter().any(|error| error.contains("未通过")));

        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn rejects_fresh_gate_record_with_stale_manifest_capture() {
        let (store, mut state) = evidence_fixture("stale-manifest");
        let report = "结论：通过\n- 证据：ui/market-dark-960x760.png（960x760、1280x800）\n";
        // 模拟：manifest 仍来自旧代码/旧捕获，但普通 gate run 已将 ui-aesthetic 门禁
        // 记录刷新为当前 HEAD/工作区指纹。
        write_full_manifest_with_capture(
            &store,
            "old-head",
            "old-fingerprint",
            "old-content-fingerprint",
        );
        let (git_head, fingerprint) =
            crate::git::workspace_fingerprint(&store.repo_root).expect("workspace fingerprint");
        let record = state.gates.get_mut(UI_GATE_NAME).expect("record");
        record.git_head = git_head;
        record.fingerprint = fingerprint;

        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(
            errors
                .iter()
                .any(|error| error.contains("manifest.json") && error.contains("已过期")),
            "门禁记录新但 manifest 捕获指纹过期时必须拒绝: {errors:#?}"
        );
        assert!(
            !errors
                .iter()
                .any(|error| error.contains("缺少 ui capture 捕获指纹元数据")),
            "存在 capture 字段但内容过期不应误报为缺少元数据: {errors:#?}"
        );
        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn rejects_manifest_without_capture_metadata() {
        let (store, state) = evidence_fixture("legacy-manifest");
        let report = "结论：通过\n- 证据：ui/market-dark-960x760.png（960x760、1280x800）\n";
        let shots = write_full_matrix_pngs(&store);
        let manifest = json!({
            "taskId": store.id,
            "pass": true,
            "shots": shots,
            "failures": [],
        });
        fs::write(
            store.task_dir.join("ui/manifest.json"),
            serde_json::to_string_pretty(&manifest).expect("serialize manifest"),
        )
        .expect("write legacy manifest");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(
            errors.iter().any(|error| error.contains("捕获指纹元数据")),
            "旧 schema manifest 缺少捕获指纹时必须拒绝: {errors:#?}"
        );
        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn product_review_rejects_manifest_claiming_pass_with_failures_or_p1() {
        let (store, state) = evidence_fixture("contradictory-manifest");
        let report = "结论：通过\n- 证据：ui/market-dark-960x760.png（960x760、1280x800）\n";
        let manifest_path = store.task_dir.join("ui/manifest.json");
        let full_manifest: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).expect("read manifest"))
                .expect("parse manifest");

        let mut with_failures = full_manifest.clone();
        with_failures["failures"] = json!(["阻断失败仍未清除"]);
        fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&with_failures).expect("serialize manifest"),
        )
        .expect("write contradictory failures manifest");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(
            errors.iter().any(|error| {
                error.contains("独立失败校验") && error.contains("阻断失败仍未清除")
            }),
            "pass=true 但含 failures 的 manifest 必须被拒绝: {errors:#?}"
        );

        let mut with_p1 = full_manifest.clone();
        with_p1["shots"][0]["metrics"] = json!({
            "blocking": true,
            "violations": [{
                "kind": "contrast",
                "severity": "P1",
                "element": "market: text",
                "message": "2.0:1"
            }]
        });
        fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&with_p1).expect("serialize manifest"),
        )
        .expect("write contradictory P1 manifest");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(
            errors
                .iter()
                .any(|error| error.contains("独立失败校验") && error.contains("contrast")),
            "pass=true 但含 P1 violation 的 manifest 必须被拒绝: {errors:#?}"
        );

        let mut with_blocking = full_manifest;
        with_blocking["shots"][0]["metrics"] = json!({
            "blocking": true,
            "violations": []
        });
        fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&with_blocking).expect("serialize manifest"),
        )
        .expect("write contradictory blocking manifest");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(
            errors
                .iter()
                .any(|error| error.contains("独立失败校验") && error.contains("blocking")),
            "pass=true 但 blocking=true 的 manifest 必须被拒绝: {errors:#?}"
        );
        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn rejects_partial_capture_manifest_matrix() {
        let (store, state) = evidence_fixture("partial-matrix");
        let report = "结论：通过\n- 证据：ui/strategy-dark-1440x900.png（960x760、1280x800）\n";
        // 原绕过示例：仅捕获 --sizes 1440x900 --pages strategy，再在报告里写 960x760。
        let partial_name = "strategy-dark-1440x900.png";
        fs::write(store.task_dir.join("ui").join(partial_name), b"png")
            .expect("write partial screenshot");
        let full_manifest: Value = serde_json::from_str(
            &fs::read_to_string(store.task_dir.join("ui/manifest.json")).expect("read manifest"),
        )
        .expect("parse manifest");
        let capture = full_manifest
            .get("capture")
            .cloned()
            .expect("manifest capture");
        write_manifest_shots_with_capture(
            &store,
            vec![json!({
                "page": "strategy",
                "theme": "dark",
                "window": { "width": 1440, "height": 900, "scale": 1.0 },
                "screenshot": partial_name,
            })],
            capture["gitHead"].as_str().expect("gitHead"),
            capture["fingerprint"].as_str().expect("fingerprint"),
            capture["contentFingerprint"]
                .as_str()
                .expect("contentFingerprint"),
        );

        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        let matrix_error = errors
            .iter()
            .find(|error| error.contains("完整默认矩阵"))
            .unwrap_or_else(|| panic!("局部捕获必须被拒绝: {errors:#?}"));
        assert!(
            matrix_error.contains("market-loading-dark-960x760"),
            "{matrix_error}"
        );
        assert!(
            matrix_error.contains("account-login-light-1440x900"),
            "{matrix_error}"
        );
        assert!(
            matrix_error.contains("strategy-template-dark-960x760"),
            "{matrix_error}"
        );
        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn rejects_any_missing_required_shot_or_file_in_manifest_matrix() {
        let (store, state) = evidence_fixture("missing-shot");
        let report =
            "结论：通过\n- 证据：ui/market-dark-960x760.png（960x760、1280x800、1440x900）\n";
        let manifest_path = store.task_dir.join("ui/manifest.json");
        let full_manifest: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).expect("read manifest"))
                .expect("parse manifest");

        // 缺少任一必需 (page, theme, window) shot 都必须拒绝。
        for (page, theme, width, height) in required_shot_specs() {
            let label = format!("{page}-{theme}-{width}x{height}");
            let expected_screenshot = format!("{label}.png");
            let mut manifest = full_manifest.clone();
            manifest["shots"]
                .as_array_mut()
                .expect("shots array")
                .retain(|shot| shot["screenshot"].as_str() != Some(expected_screenshot.as_str()));
            fs::write(
                &manifest_path,
                serde_json::to_string_pretty(&manifest).expect("serialize manifest"),
            )
            .expect("write manifest");
            let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
            assert!(
                errors
                    .iter()
                    .any(|error| error.contains(&label) && error.contains("完整默认矩阵")),
                "缺少必需 shot {label} 时必须拒绝: {errors:#?}"
            );
        }

        // 必需画幅存在但对应截图文件缺失时必须拒绝。
        fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&full_manifest).expect("serialize manifest"),
        )
        .expect("restore manifest");
        let missing_file = store.task_dir.join("ui/account-login-light-1440x900.png");
        fs::remove_file(&missing_file).expect("remove required png");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(
            errors.iter().any(|error| {
                error.contains("account-login-light-1440x900")
                    && error.contains("截图文件")
                    && error.contains("缺失")
            }),
            "必需截图文件缺失时必须拒绝: {errors:#?}"
        );
        fs::write(&missing_file, b"png").expect("restore required png");

        // shot 的 screenshot 文件名与 (page, theme, window) 不对应时必须拒绝。
        let mut mismatched = full_manifest;
        for shot in mismatched["shots"].as_array_mut().expect("shots array") {
            if shot["page"] == "market"
                && shot["theme"] == "dark"
                && shot["window"]["width"] == 960.0
                && shot["window"]["height"] == 760.0
            {
                shot["screenshot"] = json!("account-dark-960x760.png");
            }
        }
        fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&mismatched).expect("serialize manifest"),
        )
        .expect("write mismatched manifest");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(
            errors
                .iter()
                .any(|error| error.contains("market-dark-960x760") && error.contains("期望")),
            "画幅与截图文件名不匹配时必须拒绝: {errors:#?}"
        );
        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn accepts_captured_evidence_after_same_content_commit() {
        let (store, state) = evidence_fixture("empty-commit");
        let report = "结论：通过\n- 证据：ui/market-dark-960x760.png（960x760、1280x800）\n";
        assert!(
            verify_product_review_evidence(&store, &state, report)
                .expect("verify")
                .is_empty()
        );
        // 空提交只改变 HEAD 与工作区指纹，不改变文件内容；捕获证据仍对应当前内容。
        crate::git::run_git(
            &store.repo_root,
            &["commit", "--allow-empty", "-q", "-m", "noop"],
        )
        .expect("empty commit");
        let errors = verify_product_review_evidence(&store, &state, report).expect("verify");
        assert!(
            errors.is_empty(),
            "同内容提交不应使已绑定的 UI 证据失效: {errors:#?}"
        );
        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn window_size_requires_minimum_and_larger_viewport() {
        let (store, state) = evidence_fixture("window-sizes");
        let base = "结论：通过\n证据：ui/market-dark-960x760.png\n";

        for single in ["960×760", "960x760", "1280x800", "1440x900"] {
            let report = format!("{base}{single}\n");
            let errors = verify_product_review_evidence(&store, &state, &report).expect("verify");
            assert!(
                errors.iter().any(|error| error.contains("窗口尺寸")),
                "单一尺寸 {single} 应被拒绝: {errors:#?}"
            );
        }
        for pair in [
            "960×760 / 1280×800",
            "960x760 / 1440x900",
            "960X760 / 1280X800",
        ] {
            let report = format!("{base}{pair}\n");
            let errors = verify_product_review_evidence(&store, &state, &report).expect("verify");
            assert!(
                !errors.iter().any(|error| error.contains("窗口尺寸")),
                "合法尺寸组合 {pair} 不应报窗口尺寸错误: {errors:#?}"
            );
        }
        let _ = fs::remove_dir_all(&store.repo_root);
    }

    #[test]
    fn capture_out_must_match_task_ui_dir_and_cleanup_removes_old_artifacts() {
        let store = temp_store("out");
        let default_dir = resolve_ui_out_dir(&store, None).expect("default out dir");
        let relative = resolve_ui_out_dir(&store, Some(Path::new("docs/tasks/feature-ui/ui")))
            .expect("task ui out dir");
        assert_eq!(default_dir, relative);

        let elsewhere = store.repo_root.join("elsewhere");
        let error = resolve_ui_out_dir(&store, Some(&elsewhere))
            .expect_err("custom out dir outside task ui must be rejected");
        assert!(error.to_string().contains("必须指向"), "{error:#}");

        fs::write(default_dir.join("old.png"), b"png").expect("write old png");
        fs::write(default_dir.join("manifest.json"), b"{}").expect("write old manifest");
        fs::write(default_dir.join("run.log"), b"log").expect("write old log");
        fs::create_dir_all(default_dir.join(".config")).expect("create config dir");
        fs::write(default_dir.join(".config/theme.json"), b"{}").expect("write old config");
        clear_ui_artifacts(&default_dir).expect("clear artifacts");
        assert!(default_dir.is_dir());
        assert_eq!(fs::read_dir(&default_dir).expect("read ui dir").count(), 0);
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
