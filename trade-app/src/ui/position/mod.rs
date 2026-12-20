//! 持仓管理面板。
//!
//! 页面内提供“本地持仓 / 币安仓位”两个标签：本地持仓维护服务端持仓记录，
//! 币安仓位使用 API Key/Secret 查询币安合约账户当前仓位。两个子面板通过
//! 同一个 [`crate::gateway::PositionGateway`] 注入连接。

mod binance;
mod local;

use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::gateway::PositionGateway;

use binance::BinancePositionPanel;
use local::LocalPositionPanel;

/// 持仓管理页内部的功能标签。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PositionTab {
    /// 服务端本地持仓列表。
    Local,
    /// 币安合约账户实时仓位。
    Binance,
}

/// 持仓管理视图，包含本地持仓与币安仓位两个标签页。
pub struct PositionPanel {
    local: Entity<LocalPositionPanel>,
    binance: Entity<BinancePositionPanel>,
    tab: PositionTab,
}

impl PositionPanel {
    /// 创建持仓面板及两个子标签视图。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let local = cx.new(|cx| LocalPositionPanel::new(window, cx));
        let binance = cx.new(|cx| BinancePositionPanel::new(window, cx));
        Self {
            local,
            binance,
            tab: PositionTab::Local,
        }
    }

    /// 接收根视图建立或清除的网关连接，并注入两个子面板。
    pub fn set_gateway(
        &mut self,
        gateway: Option<Arc<dyn PositionGateway>>,
        cx: &mut Context<Self>,
    ) {
        self.local.update(cx, |panel, cx| {
            panel.set_gateway(gateway.clone(), cx);
        });
        self.binance.update(cx, |panel, cx| {
            panel.set_gateway(gateway, cx);
        });
    }

    fn tab_button(&self, tab: PositionTab, label: &'static str, cx: &mut Context<Self>) -> Button {
        let active = self.tab == tab;
        let tab_key: usize = match tab {
            PositionTab::Local => 0,
            PositionTab::Binance => 1,
        };
        let mut button = Button::new(("position-tab", tab_key)).label(label);
        if active {
            button = button.secondary();
        } else {
            button = button.ghost();
        }
        button.on_click(
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                this.tab = tab;
                cx.notify();
            }),
        )
    }
}

impl Render for PositionPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let local_tab = self.tab_button(PositionTab::Local, "本地持仓", cx);
        let binance_tab = self.tab_button(PositionTab::Binance, "币安仓位", cx);
        let active_panel: AnyElement = match self.tab {
            PositionTab::Local => self.local.clone().into_any_element(),
            PositionTab::Binance => self.binance.clone().into_any_element(),
        };

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_4()
                    .pt_4()
                    .gap_2()
                    .items_center()
                    .child(local_tab)
                    .child(binance_tab),
            )
            .child(div().flex_1().min_h_0().child(active_panel))
    }
}
