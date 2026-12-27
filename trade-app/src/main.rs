//! `trade-app` 桌面客户端入口。
//!
//! 本文件只负责打开平台窗口并挂载根视图，业务装配位于各模块。

mod account_store;
mod app;
mod config_path;
mod gateway;
mod proxy_store;
mod session;
mod session_store;
mod single_instance;
mod theme_store;
mod ui;
#[cfg(test)]
mod ui_snapshot;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

use crate::app::TradeApp;
use crate::single_instance::{APP_INSTANCE_PORT, SingleInstanceError, SingleInstanceGuard};

/// 是否请求无头（无显示服务器）启动：`--headless` 参数或 `ZED_HEADLESS` 环境变量。
///
/// 无头模式用于产品 UI 的无头验证（配合 `GPUI_KIT_DRIVER` 驱动协议与离屏
/// 渲染），不连接 X11/Wayland，也不占用单实例端口。
fn headless_requested() -> bool {
    if std::env::args().any(|arg| arg == "--headless") {
        return true;
    }
    std::env::var_os("ZED_HEADLESS").is_some_and(|value| !value.is_empty())
}

fn main() {
    let headless = headless_requested();

    // 全局只允许一个实例；guard 持有至 main 结束，端口随进程退出自动释放。
    // 无头模式不占用单实例端口，避免与桌面端运行中的实例互相阻塞。
    let _instance_guard = if headless {
        None
    } else {
        match SingleInstanceGuard::acquire(APP_INSTANCE_PORT) {
            Ok(guard) => Some(guard),
            Err(SingleInstanceError::AlreadyRunning) => {
                eprintln!("trade-app 已在运行，只允许一个进程实例");
                return;
            }
            Err(error) => {
                eprintln!("无法初始化单实例检查：{error}");
                return;
            }
        }
    };

    let application = if headless {
        gpui_kit::platform::headless()
    } else {
        gpui_kit::application()
    };

    application.with_assets(gpui_kit::assets::Assets).run(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply_theme(theme_store::load(), cx);
        let bounds = Bounds::centered(None, size(px(1180.), px(900.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(960.), px(760.))),
            // 使用客户端标题栏，由 TitleBar 统一绘制最小化、最大化/恢复、关闭按钮。
            window_decorations: Some(WindowDecorations::Client),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| TradeApp::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
}
