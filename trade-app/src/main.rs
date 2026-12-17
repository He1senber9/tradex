//! `trade-app` 桌面客户端入口。
//!
//! 本文件只负责打开平台窗口并挂载根视图，业务装配位于各模块。

mod app;
mod gateway;
mod ui;

use gpui_kit::*;

use crate::app::TradeApp;

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            let bounds = Bounds::centered(None, size(px(960.), px(640.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| TradeApp::new(window, cx)),
            )
            .detach_and_log_err(cx);
        });
}
