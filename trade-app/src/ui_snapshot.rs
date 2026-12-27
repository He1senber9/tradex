//! 无头产品 UI 快照与审美指标 harness（仅测试构建）。
//!
//! 通过 GPUI 的 `HeadlessAppContext` + WGPU 离屏渲染，在不依赖 X11/Wayland
//! 显示服务器的前提下渲染真实 `trade-app` 界面，输出 PNG 截图与机读
//! `manifest.json`，并执行可机检的审美指标（对比度、越界/裁剪/重叠、
//! 间距网格、最小点击区）。
//!
//! 环境变量：
//! - `TRADE_APP_UI_OUT`：产物目录（默认 `target/ui-shots`）；
//! - `TRADE_APP_UI_SIZES`：窗口尺寸列表，形如 `960x760,1280x800,1440x900`；
//! - `TRADE_APP_UI_PAGES`：场景列表（默认全部）；
//! - `TRADE_APP_UI_TASK_ID`：任务 ID，写入 manifest。
//!
//! 由 `teamctl ui capture <task-id>` 调用，产物写入 `docs/tasks/<id>/ui/`。

#![cfg(test)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use gpui_kit::component::ThemeMode;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Context, Entity, Render, Window, px, size};
use serde_json::{Value, json};

use crate::app::{AccountTab, Page, TradeApp};
use crate::ui::metrics::{self, ElementBox, Violation};
use crate::ui::theme;

/// 默认窗口尺寸矩阵：最小窗口、常规窗口、宽屏窗口。
const DEFAULT_SIZES: &[(f32, f32)] = &[(960.0, 760.0), (1280.0, 800.0), (1440.0, 900.0)];

/// 默认场景矩阵。
const DEFAULT_SCENARIOS: &[&str] = &[
    "market",
    "market-error",
    "account",
    "account-dialog",
    "strategy",
];

/// 主题矩阵：深色与浅色。
const THEMES: &[ThemeMode] = &[ThemeMode::Dark, ThemeMode::Light];

/// 每个场景必须出现的可交互元素路径（缺失即视为渲染缺陷）。
const REQUIRED_ELEMENTS: &[(&str, &str)] = &[
    ("*", "theme-toggle"),
    ("*", "window-minimize"),
    ("*", "window-maximize"),
    ("*", "window-close"),
    // 数据展示区进入可访问元素树（机检覆盖）：缺失说明可访问性装饰被移除。
    ("*", "network-status-button"),
    ("market", "order-book-card"),
    ("market", "trade-panel"),
    ("market", "market-bottom-panel"),
    ("market", "kline-field-"),
    ("market-error", "order-book-card"),
    ("market-error", "trade-panel"),
    ("account", "account-info-"),
    ("account", "account-profit-card"),
    ("account-dialog", "exchange-dialog-overlay"),
    ("strategy", "strategy-empty-state"),
];

/// 串行化并发测试，避免两次捕获同时写同一产物目录。
static CAPTURE_LOCK: Mutex<()> = Mutex::new(());

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn out_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("TRADE_APP_UI_OUT")
        && !dir.trim().is_empty()
    {
        let path = PathBuf::from(dir);
        // 相对路径以工作区根目录为基准：cargo 运行测试时的工作目录是包目录。
        return if path.is_absolute() {
            path
        } else {
            workspace_root().join(path)
        };
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("target"));
    target.join("ui-shots")
}

fn parse_sizes() -> Vec<(f32, f32)> {
    let Ok(raw) = std::env::var("TRADE_APP_UI_SIZES") else {
        return DEFAULT_SIZES.to_vec();
    };
    let parsed: Vec<(f32, f32)> = raw
        .split(',')
        .filter_map(|item| {
            let (w, h) = item.trim().split_once(['x', 'X'])?;
            Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
        })
        .collect();
    if parsed.is_empty() {
        DEFAULT_SIZES.to_vec()
    } else {
        parsed
    }
}

fn parse_scenarios() -> Vec<String> {
    let Ok(raw) = std::env::var("TRADE_APP_UI_PAGES") else {
        return DEFAULT_SCENARIOS.iter().map(|s| (*s).to_owned()).collect();
    };
    let parsed: Vec<String> = raw
        .split(',')
        .map(|item| item.trim().to_owned())
        .filter(|item| DEFAULT_SCENARIOS.contains(&item.as_str()))
        .collect();
    if parsed.is_empty() {
        DEFAULT_SCENARIOS.iter().map(|s| (*s).to_owned()).collect()
    } else {
        parsed
    }
}

fn normalize_role(role: gpui_kit::Role) -> String {
    format!("{role:?}")
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}

fn to_element_box(snapshot: &gpui_kit::test::ElementSnapshot) -> ElementBox {
    let bounds = snapshot.bounds();
    let path = snapshot
        .path()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("/");
    ElementBox {
        path,
        role: snapshot.role().map(normalize_role),
        label: snapshot.label().map(str::to_owned),
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        width: f32::from(bounds.size.width),
        height: f32::from(bounds.size.height),
        visible: snapshot.visible(),
        disabled: snapshot.disabled().unwrap_or(false),
    }
}

fn context() -> gpui_kit::HeadlessAppContext {
    let mut cx = gpui_kit::HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(gpui_kit::assets::Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    cx
}

struct Shell {
    app: Entity<TradeApp>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        self.app.clone()
    }
}

fn apply_scenario(app: &Entity<TradeApp>, cx: &mut gpui_kit::App, scenario: &str, mode: ThemeMode) {
    app.update(cx, |app, cx| {
        app.theme = mode;
        app.page = match scenario {
            "account" | "account-dialog" => Page::Account,
            "strategy" => Page::Strategy,
            _ => Page::Market,
        };
        app.account_tab = AccountTab::Management;
        app.exchange_dialog = if scenario == "account-dialog" {
            Some(crate::account_store::ExchangeProvider::Binance)
        } else {
            None
        };
        app.market.update(cx, |panel, _| match scenario {
            "market" => panel.apply_ui_fixture(),
            "market-error" => panel.apply_ui_error_fixture(),
            _ => panel.reset_ui_fixture(),
        });
        cx.notify();
    });
}

/// 执行一次完整的无头捕获，返回 manifest JSON。
fn capture() -> Value {
    let _guard = CAPTURE_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let out_dir = out_dir();
    fs::create_dir_all(&out_dir).expect("create ui output dir");

    let sizes = parse_sizes();
    let scenarios = parse_scenarios();
    let task_id = std::env::var("TRADE_APP_UI_TASK_ID").unwrap_or_default();

    let mut failures: Vec<String> = Vec::new();
    let mut shots: Vec<Value> = Vec::new();

    for (width, height) in &sizes {
        // 每个窗口尺寸使用独立上下文与新窗口：离屏渲染目标尺寸在窗口创建时确定，
        // 运行时 resize 不会扩展渲染区域（会产生未渲染的黑边）。
        let mut cx = context();
        cx.update(|cx| theme::apply_theme(ThemeMode::Dark, cx));
        let app_slot: std::rc::Rc<std::cell::RefCell<Option<Entity<TradeApp>>>> =
            std::rc::Rc::new(std::cell::RefCell::new(None));
        let app_slot_for_build = app_slot.clone();
        let window = cx
            .open_window(size(px(*width), px(*height)), move |window, cx| {
                let app = cx.new(|cx| TradeApp::new_for_test(window, cx));
                *app_slot_for_build.borrow_mut() = Some(app.clone());
                cx.new(|_| Shell { app })
            })
            .unwrap_or_else(|error| {
                panic!("无头离屏渲染不可用（renderer_unavailable）：{error:#}");
            });
        let handle: AnyWindowHandle = window.into();
        let app = app_slot.borrow_mut().take().expect("app entity");
        cx.simulate_window_scale_factor_change(handle, 1.0);

        for scenario in &scenarios {
            for mode in THEMES {
                let palette = theme::palette(*mode);
                // 切换主题与场景：只更新状态与主题 token，不重建视图。
                cx.update(|cx| theme::apply_theme(*mode, cx));
                cx.update(|cx| apply_scenario(&app, cx, scenario, *mode));
                cx.update_window(handle, |_, window, cx| {
                    window.refresh();
                    window.render_frame(cx);
                    window.render_frame(cx);
                })
                .expect("apply scenario and render window");

                let elements: Vec<ElementBox> = cx
                    .update_window(handle, |_, window, cx| {
                        window.render_frame(cx);
                        window.elements().iter().map(to_element_box).collect()
                    })
                    .expect("collect elements");

                let image = match cx.capture_screenshot(handle) {
                    Ok(image) => image,
                    Err(error) => {
                        failures.push(format!(
                            "renderer_unavailable: {scenario}-{}-{width:.0}x{height:.0}: {error:#}",
                            palette.name
                        ));
                        continue;
                    }
                };
                let file_name = format!("{scenario}-{}-{width:.0}x{height:.0}.png", palette.name);
                let path = out_dir.join(&file_name);
                image.save(&path).expect("save screenshot png");

                let scale = cx
                    .update_window(handle, |_, window, _| window.scale_factor())
                    .unwrap_or(1.0);
                let mut violations: Vec<Violation> =
                    metrics::check_elements(&elements, *width, *height);
                let expected_width = (width * scale).round() as u32;
                let expected_height = (height * scale).round() as u32;
                if image.width() != expected_width || image.height() != expected_height {
                    violations.push(Violation {
                        kind: "render".to_owned(),
                        severity: "P1".to_owned(),
                        element: file_name.clone(),
                        message: format!(
                            "截图尺寸 {}x{} 与期望 {}x{} 不一致",
                            image.width(),
                            image.height(),
                            expected_width,
                            expected_height
                        ),
                        value: 0.0,
                    });
                }
                let mut seen = std::collections::HashSet::new();
                let mut black = 0usize;
                let total = (image.width() * image.height()).max(1) as usize;
                for pixel in image.pixels() {
                    if pixel.0[0] == 0 && pixel.0[1] == 0 && pixel.0[2] == 0 {
                        black += 1;
                    }
                    if seen.len() <= 64 {
                        seen.insert(pixel.0);
                    }
                }
                let colors = seen.len();
                if colors < 8 {
                    violations.push(Violation {
                        kind: "render".to_owned(),
                        severity: "P1".to_owned(),
                        element: file_name.clone(),
                        message: format!("截图疑似空白（仅有 {colors} 种颜色）"),
                        value: colors as f32,
                    });
                }
                // 主题配色不含纯黑，出现纯黑像素即说明渲染区域未覆盖窗口（黑边）。
                let black_ratio = black as f32 / total as f32;
                if black_ratio > 0.005 {
                    violations.push(Violation {
                        kind: "render".to_owned(),
                        severity: "P1".to_owned(),
                        element: file_name.clone(),
                        message: format!(
                            "渲染区域未覆盖窗口：纯黑像素 {black} / {total}（{:.1}%）",
                            black_ratio * 100.0
                        ),
                        value: black_ratio * 100.0,
                    });
                }
                violations.extend(metrics::check_contrast(palette));

                let paths: Vec<&str> = elements
                    .iter()
                    .map(|element| element.path.as_str())
                    .collect();
                for (scenario_filter, required) in REQUIRED_ELEMENTS {
                    if *scenario_filter != "*" && *scenario_filter != scenario.as_str() {
                        continue;
                    }
                    if !paths.iter().any(|path| path.contains(required)) {
                        failures.push(format!(
                            "缺少必需元素 `{required}`：{scenario}-{}-{width:.0}x{height:.0}",
                            palette.name
                        ));
                    }
                }

                let contrast: Vec<Value> = palette
                    .contrast_pairs()
                    .into_iter()
                    .map(|(pair, foreground, background)| {
                        let ratio = metrics::contrast_ratio(foreground, background);
                        json!({
                            "pair": pair,
                            "foreground": format!("#{foreground:06X}"),
                            "background": format!("#{background:06X}"),
                            "ratio": (ratio * 100.0).round() / 100.0,
                            "threshold": metrics::CONTRAST_THRESHOLD,
                            "pass": ratio + f32::EPSILON >= metrics::CONTRAST_THRESHOLD,
                        })
                    })
                    .collect();

                let blocking = metrics::blocking(&violations);
                if blocking {
                    failures.push(format!(
                        "存在阻断级(P1)审美指标违规：{scenario}-{}-{width:.0}x{height:.0}",
                        palette.name
                    ));
                }

                shots.push(json!({
                    "page": scenario,
                    "theme": palette.name,
                    "window": { "width": width, "height": height, "scale": scale },
                    "screenshot": file_name,
                    "pixelSize": { "width": image.width(), "height": image.height() },
                    "elements": elements,
                    "metrics": {
                        "contrast": contrast,
                        "violations": violations,
                        "blocking": blocking,
                        "uniqueColors": colors,
                        "pureBlackRatio": (black_ratio * 10000.0).round() / 10000.0,
                    },
                }));
            }
        }
    }

    let pass = failures.is_empty();
    json!({
        "schemaVersion": 1,
        "taskId": task_id,
        "generatedAt": chrono::Utc::now().to_rfc3339(),
        "environment": {
            "platform": "linux-headless",
            "renderer": "wgpu-offscreen",
            "textSystem": "system-cosmic-text",
        },
        "shots": shots,
        "failures": failures,
        "pass": pass,
    })
}

fn capture_and_write() -> Value {
    let manifest = capture();
    let out_dir = out_dir();
    let path = out_dir.join("manifest.json");
    let text = serde_json::to_string_pretty(&manifest).expect("serialize manifest");
    fs::write(&path, text).expect("write manifest");
    manifest
}

fn summarize_failures(manifest: &Value) -> String {
    let mut lines = Vec::new();
    if let Some(failures) = manifest.get("failures").and_then(Value::as_array) {
        for failure in failures {
            lines.push(format!("- {}", failure.as_str().unwrap_or_default()));
        }
    }
    if let Some(shots) = manifest.get("shots").and_then(Value::as_array) {
        for shot in shots {
            let Some(violations) = shot
                .get("metrics")
                .and_then(|metrics| metrics.get("violations"))
                .and_then(Value::as_array)
            else {
                continue;
            };
            for violation in violations {
                let kind = violation.get("kind").and_then(Value::as_str).unwrap_or("");
                let severity = violation
                    .get("severity")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let element = violation
                    .get("element")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let message = violation
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                lines.push(
                    format!(
                        "- [{}][{}] {} {}: {}",
                        shot.get("page").and_then(Value::as_str).unwrap_or(""),
                        shot.get("theme").and_then(Value::as_str).unwrap_or(""),
                        severity,
                        kind,
                        element
                    ) + if message.is_empty() { "" } else { message },
                );
            }
        }
    }
    lines.join("\n")
}

#[cfg_attr(
    target_os = "windows",
    ignore = "gpui_platform_windows 无头模式无图形/文本后端与离屏渲染器，无法生成截图"
)]
#[test]
fn ui_snapshot_renders_matrix() {
    let manifest = capture_and_write();
    let shots = manifest
        .get("shots")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    assert!(shots > 0, "无头快照未产出任何截图：{manifest:#}");
    let failures = manifest
        .get("failures")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    assert_eq!(
        failures,
        0,
        "无头快照存在失败项：\n{}",
        summarize_failures(&manifest)
    );
}

#[cfg_attr(
    target_os = "windows",
    ignore = "gpui_platform_windows 无头模式无图形/文本后端与离屏渲染器，无法生成截图"
)]
#[test]
fn ui_aesthetic_gate() {
    let manifest = capture_and_write();
    let pass = manifest
        .get("pass")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(
        pass,
        "ui-aesthetic 门禁未通过：\n{}",
        summarize_failures(&manifest)
    );
    println!(
        "ui-aesthetic: {} 张截图全部通过指标检查（输出目录 {}）",
        manifest
            .get("shots")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
        out_dir().display()
    );
}

#[cfg_attr(
    target_os = "windows",
    ignore = "gpui_platform_windows 无头模式无图形/文本后端与离屏渲染器，无法生成截图"
)]
#[test]
fn labeled_text_elements_are_observed() {
    // 回归：带 id + Role::Label + aria_label/aria_value 并调用 test_support() 的文本容器
    // 必须进入无头观察元素树，供 manifest 与机检（越界/重叠/网格）使用。
    use gpui_kit::base::TestSupportExt as _;
    use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _, Styled as _};
    struct Probe;
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
            gpui_kit::div()
                .id("probe-text")
                .role(gpui_kit::Role::Label)
                .aria_label("最新价")
                .aria_value("44310.99")
                .w(px(120.))
                .h(px(20.))
                .test_support()
        }
    }
    let mut cx = context();
    let window = cx
        .open_window(size(px(300.), px(200.)), |_, cx| cx.new(|_| Probe))
        .expect("open");
    let handle: AnyWindowHandle = window.into();
    let elements = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.elements()
        })
        .expect("elements");
    let observed = elements
        .iter()
        .find(|element| element.label() == Some("最新价"))
        .expect("labeled text element should be observed");
    assert_eq!(observed.value(), Some("44310.99"));
    assert_eq!(observed.bounds().size.width, px(120.));
    assert_eq!(observed.bounds().size.height, px(20.));
}
