//! 币安合约账户仓位面板。
//!
//! 用户输入币安 API Key 与 Secret 后经服务端代理查询合约账户当前仓位；凭证仅
//! 保存在当前输入框与单次请求内，不落库。

use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_decimal::Decimal;

use trade_contract::models::binance::BinanceAccountPositionsRequest;
use trade_domain::models::binance::BinancePosition;

use crate::gateway::PositionGateway;
use crate::ui::PanelStatus;

struct BinancePositionRows {
    rows: Vec<BinancePosition>,
}

impl TableDelegate for BinancePositionRows {
    fn columns_count(&self, _: &App) -> usize {
        9
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        match col {
            0 => Column::new("symbol", "交易对").width(px(105.)),
            1 => Column::new("side", "方向").width(px(55.)),
            2 => Column::new("quantity", "数量").width(px(95.)),
            3 => Column::new("entry_price", "开仓价").width(px(95.)),
            4 => Column::new("mark_price", "标记价").width(px(95.)),
            5 => Column::new("notional", "名义价值").width(px(100.)),
            6 => Column::new("unrealized_pnl", "未实现盈亏").width(px(105.)),
            7 => Column::new("leverage", "杠杆").width(px(55.)),
            _ => Column::new("liquidation_price", "强平价").width(px(95.)),
        }
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        let position = &self.rows[row];
        match col {
            0 => Some(position.symbol.clone().into()),
            1 => Some(position.side.label().to_owned().into()),
            2 => Some(decimal_text(position.quantity).into()),
            3 => Some(decimal_text(position.entry_price).into()),
            4 => Some(decimal_text(position.mark_price).into()),
            5 => Some(decimal_text(position.notional).into()),
            6 => Some(decimal_text(position.unrealized_pnl).into()),
            7 => Some(format!("{}x", position.leverage).into()),
            _ => Some(if position.liquidation_price.is_zero() {
                "—".to_owned().into()
            } else {
                decimal_text(position.liquidation_price).into()
            }),
        }
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if col == 6 {
            let pnl = self.rows[row].unrealized_pnl;
            let color = if pnl < Decimal::ZERO {
                cx.theme().chart_bearish
            } else if pnl > Decimal::ZERO {
                cx.theme().chart_bullish
            } else {
                cx.theme().muted_foreground
            };
            return div()
                .text_color(color)
                .child(decimal_text(pnl))
                .into_any_element();
        }
        self.cell_label(row, col, cx).map_or_else(
            || div().into_any_element(),
            |label| div().child(label).into_any_element(),
        )
    }
}

fn decimal_text(value: Decimal) -> String {
    value.normalize().to_string()
}

/// 币安账户仓位视图。
pub(crate) struct BinancePositionPanel {
    api_key: Entity<InputState>,
    api_secret: Entity<InputState>,
    gateway: Option<Arc<dyn PositionGateway>>,
    table: Entity<TableState<BinancePositionRows>>,
    connected: bool,
    total_notional: Decimal,
    total_unrealized_pnl: Decimal,
    status: PanelStatus,
}

impl BinancePositionPanel {
    /// 创建币安仓位面板及输入框、表格实体。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let api_key = cx.new(|cx| InputState::new(window, cx).placeholder("币安 API Key"));
        let api_secret = cx.new(|cx| {
            let mut state =
                InputState::new(window, cx).placeholder("币安 API Secret（仅本次查询使用）");
            state.set_masked(true, window, cx);
            state
        });
        let table =
            cx.new(|cx| TableState::new(BinancePositionRows { rows: Vec::new() }, window, cx));
        Self {
            api_key,
            api_secret,
            gateway: None,
            table,
            connected: false,
            total_notional: Decimal::ZERO,
            total_unrealized_pnl: Decimal::ZERO,
            status: PanelStatus::Disconnected,
        }
    }

    /// 接收根视图建立或清除的网关连接。
    pub(crate) fn set_gateway(
        &mut self,
        gateway: Option<Arc<dyn PositionGateway>>,
        cx: &mut Context<Self>,
    ) {
        self.gateway = gateway;
        self.connected = false;
        self.total_notional = Decimal::ZERO;
        self.total_unrealized_pnl = Decimal::ZERO;
        self.table.update(cx, |table, cx| {
            table.delegate_mut().rows.clear();
            cx.notify();
        });
        self.status = if self.gateway.is_some() {
            PanelStatus::Ready
        } else {
            PanelStatus::Disconnected
        };
        cx.notify();
    }

    fn fetch_positions(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let api_key = self.api_key.read(cx).value().trim().to_owned();
        let api_secret = self.api_secret.read(cx).value().trim().to_owned();
        if api_key.is_empty() {
            self.status = PanelStatus::Error("币安 API Key 不能为空".to_owned());
            cx.notify();
            return;
        }
        if api_secret.is_empty() {
            self.status = PanelStatus::Error("币安 API Secret 不能为空".to_owned());
            cx.notify();
            return;
        }
        self.status = PanelStatus::Loading;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    gateway.binance_positions(BinanceAccountPositionsRequest {
                        api_key,
                        api_secret,
                    })
                })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(list) => {
                            panel.connected = true;
                            panel.total_notional = list.total_notional;
                            panel.total_unrealized_pnl = list.total_unrealized_pnl;
                            panel.table.update(cx, |table, cx| {
                                table.delegate_mut().rows = list.positions;
                                cx.notify();
                            });
                            panel.status = PanelStatus::Ready;
                        }
                        Err(error) => panel.status = PanelStatus::Error(error.to_string()),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.connected = false;
        self.total_notional = Decimal::ZERO;
        self.total_unrealized_pnl = Decimal::ZERO;
        self.table.update(cx, |table, cx| {
            table.delegate_mut().rows.clear();
            cx.notify();
        });
        self.api_key
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.api_secret
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.status = if self.gateway.is_some() {
            PanelStatus::Ready
        } else {
            PanelStatus::Disconnected
        };
        cx.notify();
    }

    fn form_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let service_connected = self.gateway.is_some();
        let loading = matches!(self.status, PanelStatus::Loading);
        let mut bar = h_flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .w(px(240.))
                    .child(Input::new(&self.api_key).small().aria_label("币安 API Key")),
            )
            .child(
                div().w(px(260.)).child(
                    Input::new(&self.api_secret)
                        .small()
                        .aria_label("币安 API Secret"),
                ),
            )
            .child(
                Button::new("binance-positions-connect")
                    .primary()
                    .small()
                    .label(if self.connected {
                        "刷新仓位"
                    } else {
                        "连接币安"
                    })
                    .disabled(!service_connected || loading)
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        this.fetch_positions(cx);
                    })),
            );
        if self.connected {
            bar = bar.child(
                Button::new("binance-positions-disconnect")
                    .ghost()
                    .small()
                    .label("断开")
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, window: &mut Window, cx| {
                            this.disconnect(window, cx);
                        }),
                    ),
            );
        }
        bar
    }

    fn summary_bar(&self, cx: &App) -> impl IntoElement {
        h_flex()
            .gap_3()
            .items_center()
            .child(div().text_sm().child("币安合约账户已连接"))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!(
                        "总名义价值 {} USDT · 未实现盈亏 {} USDT",
                        decimal_text(self.total_notional),
                        decimal_text(self.total_unrealized_pnl)
                    )),
            )
    }
}

impl Render for BinancePositionPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let service_connected = self.gateway.is_some();
        let status = self.status.text();
        let is_error = self.status.is_error();

        let mut root = v_flex()
            .size_full()
            .px_4()
            .pt_2()
            .pb_4()
            .gap_3()
            .child(self.form_bar(cx));
        if self.connected {
            root = root.child(self.summary_bar(cx));
        }
        if !service_connected {
            root = root.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(cx.theme().muted_foreground)
                    .child("请先连接服务"),
            );
        } else if self.connected {
            root = root.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(DataTable::new(&self.table).stripe(true)),
            );
        } else {
            root = root.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(cx.theme().muted_foreground)
                    .child("请输入币安 API Key 与 Secret，点击连接后展示当前合约仓位"),
            );
        }

        root.child(
            div()
                .text_sm()
                .text_color(if is_error {
                    cx.theme().danger_foreground
                } else {
                    cx.theme().muted_foreground
                })
                .child(status),
        )
    }
}
