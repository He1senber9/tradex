//! 右下角网络状态入口与交易所延迟面板。
//!
//! 定期调用 `trade-web` 的公开延迟探测接口，展示各交易所是否可达及往返延迟。

use std::{sync::Arc, time::Duration};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use trade_contract::models::market::{ExchangeLatency, ExchangeLatencyList};

use crate::app::TradeApp;
use crate::gateway::MarketGateway;

/// 交易所延迟刷新间隔。
const LATENCY_REFRESH_INTERVAL: Duration = Duration::from_secs(15);

/// 网络状态面板的界面状态。
pub struct NetworkMonitor {
    gateway: Option<Arc<dyn MarketGateway>>,
    latencies: Option<ExchangeLatencyList>,
    error: Option<String>,
    popup_open: bool,
    generation: u64,
}

impl NetworkMonitor {
    /// 创建初始未加载的网络监控状态。
    pub fn new() -> Self {
        Self {
            gateway: None,
            latencies: None,
            error: None,
            popup_open: false,
            generation: 0,
        }
    }
}

impl Default for NetworkMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl TradeApp {
    /// 设置用于延迟探测的公开行情网关，并重新开始轮询。
    pub(crate) fn set_network_gateway(
        &mut self,
        gateway: Option<Arc<dyn MarketGateway>>,
        cx: &mut Context<Self>,
    ) {
        self.network.gateway = gateway;
        self.network.generation = self.network.generation.wrapping_add(1);
        let generation = self.network.generation;
        self.network.latencies = None;
        self.network.error = None;
        if let Some(gateway) = self.network.gateway.clone() {
            self.start_latency_refresh(gateway, generation, cx);
        }
        cx.notify();
    }

    fn start_latency_refresh(
        &mut self,
        gateway: Arc<dyn MarketGateway>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            loop {
                let gateway = gateway.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { gateway.exchange_latency() })
                    .await;
                let updated = this.update(cx, |app, cx| {
                    if app.network.generation != generation {
                        return false;
                    }
                    match result {
                        Ok(list) => {
                            app.network.latencies = Some(list);
                            app.network.error = None;
                        }
                        Err(error) => app.network.error = Some(error.to_string()),
                    }
                    cx.notify();
                    true
                });
                if !matches!(updated, Ok(true)) {
                    break;
                }
                cx.background_executor()
                    .timer(LATENCY_REFRESH_INTERVAL)
                    .await;
            }
        })
        .detach();
    }

    /// 右下角网络图标按钮。
    pub(crate) fn network_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let status_color = match &self.network.latencies {
            Some(list) if list.items.iter().any(|item| item.reachable) => cx.theme().chart_bullish,
            Some(_) => cx.theme().chart_bearish,
            None => cx.theme().muted_foreground,
        };

        div()
            .id("network-status-button")
            .absolute()
            .right(px(20.))
            .bottom(px(16.))
            .w(px(40.))
            .h(px(40.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                this.network.popup_open = !this.network.popup_open;
                cx.notify();
            }))
            .child(
                Icon::new(gpui_kit::assets::IconName::Globe)
                    .size(px(18.))
                    .text_color(status_color),
            )
    }

    /// 网络延迟弹窗；仅在打开时返回元素。
    pub(crate) fn network_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.network.popup_open {
            return None;
        }

        let mut card = v_flex()
            .absolute()
            .right(px(20.))
            .bottom(px(64.))
            .w(px(300.))
            .p_3()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().child("交易所网络延迟"))
                    .child(
                        Button::new("network-close")
                            .ghost()
                            .xsmall()
                            .label("✕")
                            .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                                this.network.popup_open = false;
                                cx.notify();
                            })),
                    ),
            );

        let muted = cx.theme().muted_foreground;
        match (&self.network.latencies, &self.network.error) {
            (Some(list), _) => {
                if let Some(error) = &self.network.error {
                    card = card.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().danger_foreground)
                            .child(format!("刷新失败：{error}")),
                    );
                }
                for item in &list.items {
                    card = card.child(latency_row(item, cx));
                }
                card = card.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(format!("更新于 {} UTC", list.updated_at.format("%H:%M:%S"))),
                );
            }
            (None, Some(error)) => {
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger_foreground)
                        .child(error.clone()),
                );
            }
            (None, None) => {
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("正在检测网络延迟..."),
                );
            }
        }
        Some(card.into_any_element())
    }
}

fn latency_color(latency_ms: u64, cx: &App) -> Hsla {
    if latency_ms <= 120 {
        cx.theme().success
    } else if latency_ms <= 300 {
        cx.theme().warning
    } else {
        cx.theme().danger_foreground
    }
}

fn latency_row(item: &ExchangeLatency, cx: &App) -> impl IntoElement {
    let (dot_color, text, text_color) = if item.reachable {
        let latency = item.latency_ms.unwrap_or_default();
        let color = latency_color(latency, cx);
        (color, format!("{latency} ms"), color)
    } else {
        (
            cx.theme().danger_foreground,
            "不可达 / 超时".to_owned(),
            cx.theme().danger_foreground,
        )
    };

    h_flex()
        .items_center()
        .justify_between()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(dot_color))
                .child(div().text_sm().child(item.name.clone())),
        )
        .child(div().text_sm().text_color(text_color).child(text))
}
