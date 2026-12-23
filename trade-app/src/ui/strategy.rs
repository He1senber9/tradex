//! 策略配置管理面板。
//!
//! 支持分页查看、新增、编辑和删除策略配置；策略参数以 JSON 文本编辑并在提交
//! 前校验为 JSON 对象。

use std::sync::Arc;

use std::str::FromStr;

use chrono::{Duration as ChronoDuration, NaiveDate, Utc};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive as _;
use serde_json::Value;
use uuid::Uuid;

use trade_contract::models::backtest::{BacktestResponse, CreateBacktestRequest};
use trade_contract::models::strategy::{
    CreateStrategyRequest, StrategyResponse, UpdateStrategyRequest,
};
use trade_domain::models::market::KlineInterval;

use crate::gateway::StrategyGateway;
use crate::ui::PanelStatus;
use crate::ui::table::{PaginationState, paginated_table, pagination_controls};

const PAGE_SIZE: u32 = 10;

struct StrategyRows {
    rows: Vec<StrategyResponse>,
    owner: WeakEntity<StrategyPanel>,
}

impl TableDelegate for StrategyRows {
    fn columns_count(&self, _: &App) -> usize {
        5
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        match col {
            0 => Column::new("name", "策略名称").width(px(160.)),
            1 => Column::new("strategy_type", "类型").width(px(110.)),
            2 => Column::new("symbol", "策略币对").width(px(150.)),
            3 => Column::new("updated_at", "更新时间").width(px(220.)),
            _ => Column::new("actions", "操作").width(px(220.)),
        }
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        let strategy = &self.rows[row];
        match col {
            0 => Some(strategy.name.clone().into()),
            1 => Some(strategy.strategy_type.clone().into()),
            2 => Some(strategy.symbol.clone().into()),
            3 => Some(strategy.updated_at.to_rfc3339().into()),
            4 => Some("编辑 / 删除".into()),
            _ => None,
        }
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if col == 4 {
            let strategy = self.rows[row].clone();
            let id = strategy.id;
            let edit_strategy = strategy.clone();
            let backtest_strategy = strategy;
            let edit_owner = self.owner.clone();
            let backtest_owner = self.owner.clone();
            let delete_owner = self.owner.clone();
            return h_flex()
                .gap_1()
                .child(
                    Button::new(("edit-strategy", row))
                        .xsmall()
                        .label("编辑")
                        .on_click(cx.listener(
                            move |_, _: &ClickEvent, window: &mut Window, cx| {
                                if let Some(owner) = edit_owner.upgrade() {
                                    let strategy = edit_strategy.clone();
                                    owner.update(cx, |panel, cx| {
                                        panel.start_edit(strategy, window, cx);
                                    });
                                }
                            },
                        )),
                )
                .child(
                    Button::new(("backtest-strategy", row))
                        .xsmall()
                        .label("回测")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| {
                            if let Some(owner) = backtest_owner.upgrade() {
                                let strategy = backtest_strategy.clone();
                                owner.update(cx, |panel, cx| {
                                    panel.open_backtest(strategy, cx);
                                });
                            }
                        })),
                )
                .child(
                    Button::new(("delete-strategy", row))
                        .danger()
                        .xsmall()
                        .label("删除")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| {
                            if let Some(owner) = delete_owner.upgrade() {
                                owner.update(cx, |panel, cx| panel.delete_strategy(id, cx));
                            }
                        })),
                )
                .into_any_element();
        }
        self.cell_label(row, col, cx).map_or_else(
            || div().into_any_element(),
            |label| div().child(label).into_any_element(),
        )
    }
}

/// 编辑弹窗中的一行策略参数（参数名为只读标签，参数值可编辑）。
struct EditParamRow {
    key: String,
    value: Entity<InputState>,
}

/// 策略配置管理视图。
pub struct StrategyPanel {
    name: Entity<InputState>,
    strategy_type: Entity<InputState>,
    symbol: Entity<InputState>,
    parameters: Entity<InputState>,
    edit_name: Entity<InputState>,
    edit_symbol: Entity<InputState>,
    editing_strategy_type: String,
    edit_param_rows: Vec<EditParamRow>,
    backtest_strategy: Option<StrategyResponse>,
    backtest_interval: KlineInterval,
    backtest_start_date: Entity<InputState>,
    backtest_end_date: Entity<InputState>,
    backtest_capital: Entity<InputState>,
    backtest_fee: Entity<InputState>,
    backtest_slippage: Entity<InputState>,
    backtest_position_ratio: Entity<InputState>,
    backtest_loading: bool,
    backtest_result: Option<BacktestResponse>,
    backtest_error: Option<String>,
    gateway: Option<Arc<dyn StrategyGateway>>,
    table: Entity<TableState<StrategyRows>>,
    pagination: PaginationState,
    editing: Option<Uuid>,
    status: PanelStatus,
}

impl StrategyPanel {
    /// 创建策略面板及输入框、表格实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("策略名称"));
        let strategy_type =
            cx.new(|cx| InputState::new(window, cx).placeholder("策略类型，如 GRID"));
        let symbol = cx.new(|cx| InputState::new(window, cx).placeholder("策略币对，如 BTC/USDT"));
        let parameters = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("策略参数 JSON，如 {\"fast\":5}")
                .default_value("{}")
        });
        let edit_name = cx.new(|cx| InputState::new(window, cx).placeholder("策略名称"));
        let edit_symbol =
            cx.new(|cx| InputState::new(window, cx).placeholder("策略币对，如 BTC/USDT"));
        let today = Utc::now().date_naive();
        let start = today - ChronoDuration::days(90);
        let backtest_start_date = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("开始日期 YYYY-MM-DD")
                .default_value(start.format("%Y-%m-%d").to_string())
        });
        let backtest_end_date = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("结束日期 YYYY-MM-DD")
                .default_value(today.format("%Y-%m-%d").to_string())
        });
        let backtest_capital = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("初始资金")
                .default_value("10000")
        });
        let backtest_fee = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("手续费率 %")
                .default_value("0.1")
        });
        let backtest_slippage = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("滑点率 %")
                .default_value("0.05")
        });
        let backtest_position_ratio = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("仓位比例")
                .default_value("1.0")
        });
        let owner = cx.weak_entity();
        let table = cx.new(|cx| {
            let delegate = StrategyRows {
                rows: Vec::new(),
                owner,
            };
            TableState::new(delegate, window, cx)
        });
        Self {
            name,
            strategy_type,
            symbol,
            parameters,
            edit_name,
            edit_symbol,
            editing_strategy_type: String::new(),
            edit_param_rows: Vec::new(),
            backtest_strategy: None,
            backtest_interval: KlineInterval::OneHour,
            backtest_start_date,
            backtest_end_date,
            backtest_capital,
            backtest_fee,
            backtest_slippage,
            backtest_position_ratio,
            backtest_loading: false,
            backtest_result: None,
            backtest_error: None,
            gateway: None,
            table,
            pagination: PaginationState::new(),
            editing: None,
            status: PanelStatus::Disconnected,
        }
    }

    /// 接收根视图注入的网关连接。
    pub fn set_gateway(
        &mut self,
        gateway: Option<Arc<dyn StrategyGateway>>,
        cx: &mut Context<Self>,
    ) {
        self.gateway = gateway;
        self.pagination.reset();
        self.editing = None;
        self.table.update(cx, |table, cx| {
            table.delegate_mut().rows.clear();
            cx.notify();
        });
        if self.gateway.is_some() {
            self.load_page(1, cx);
        } else {
            self.status = PanelStatus::Disconnected;
            cx.notify();
        }
    }

    fn load_page(&mut self, page: u32, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        self.status = PanelStatus::Loading;
        self.pagination.set_page(page);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.list_strategies(page, PAGE_SIZE) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(page_data) => {
                            panel.pagination.set_total(page_data.total);
                            panel.table.update(cx, |table, cx| {
                                table.delegate_mut().rows = page_data.items;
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

    fn start_edit(
        &mut self,
        strategy: StrategyResponse,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 行数据由表格渲染阶段传入，避免在表格更新期间再次读取 TableState 导致 panic。
        self.editing = Some(strategy.id);
        self.editing_strategy_type = strategy.strategy_type.clone();
        self.edit_name
            .update(cx, |state, cx| state.set_value(strategy.name, window, cx));
        self.edit_symbol
            .update(cx, |state, cx| state.set_value(strategy.symbol, window, cx));
        self.edit_param_rows.clear();
        if let Some(parameters) = strategy.parameters.as_object() {
            for (key, value) in parameters {
                let value_text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                let value_input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("参数值")
                        .default_value(value_text)
                });
                self.edit_param_rows.push(EditParamRow {
                    key: key.clone(),
                    value: value_input,
                });
            }
        }
        cx.notify();
    }

    fn close_edit_modal(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let name = self.name.read(cx).value().trim().to_owned();
        let strategy_type = self.strategy_type.read(cx).value().trim().to_owned();
        let symbol = self.symbol.read(cx).value().trim().to_owned();
        let parameters_text = self.parameters.read(cx).value().trim().to_owned();

        let parameters: Value = match serde_json::from_str::<Value>(&parameters_text) {
            Ok(value) if value.is_object() => value,
            _ => {
                self.status = PanelStatus::Error("策略参数必须是合法的 JSON 对象".to_owned());
                cx.notify();
                return;
            }
        };
        if name.is_empty() {
            self.status = PanelStatus::Error("策略名称不能为空".to_owned());
            cx.notify();
            return;
        }
        if strategy_type.is_empty() {
            self.status = PanelStatus::Error("策略类型不能为空".to_owned());
            cx.notify();
            return;
        }
        if symbol.is_empty() {
            self.status = PanelStatus::Error("策略币对不能为空".to_owned());
            cx.notify();
            return;
        }

        let request = CreateStrategyRequest {
            name,
            strategy_type,
            symbol,
            parameters,
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.create_strategy(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => panel.load_page(panel.pagination.page(), cx),
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn submit_update(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.editing else {
            return;
        };
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let name = self.edit_name.read(cx).value().trim().to_owned();
        let symbol = self.edit_symbol.read(cx).value().trim().to_owned();

        let mut parameters = serde_json::Map::new();
        for row in &self.edit_param_rows {
            let key = row.key.clone();
            let value_text = row.value.read(cx).value().trim().to_owned();
            if key.is_empty() && value_text.is_empty() {
                continue;
            }
            if key.is_empty() {
                self.status = PanelStatus::Error("参数名不能为空".to_owned());
                cx.notify();
                return;
            }
            if parameters.contains_key(&key) {
                self.status = PanelStatus::Error(format!("参数名重复：{key}"));
                cx.notify();
                return;
            }
            // 数字、布尔值、对象等按 JSON 解析；其余按普通字符串保存。
            let value = serde_json::from_str::<Value>(&value_text)
                .unwrap_or_else(|_| Value::String(value_text));
            parameters.insert(key, value);
        }
        let parameters = Value::Object(parameters);

        if name.is_empty() {
            self.status = PanelStatus::Error("策略名称不能为空".to_owned());
            cx.notify();
            return;
        }
        if symbol.is_empty() {
            self.status = PanelStatus::Error("策略币对不能为空".to_owned());
            cx.notify();
            return;
        }

        let request = UpdateStrategyRequest {
            name: Some(name),
            strategy_type: None,
            symbol: Some(symbol),
            parameters: Some(parameters),
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.update_strategy(id, request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => {
                        panel.editing = None;
                        panel.load_page(panel.pagination.page(), cx);
                    }
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn delete_strategy(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.delete_strategy(id) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(()) => panel.load_page(panel.pagination.page(), cx),
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn open_backtest(&mut self, strategy: StrategyResponse, cx: &mut Context<Self>) {
        self.backtest_strategy = Some(strategy);
        self.backtest_loading = false;
        self.backtest_result = None;
        self.backtest_error = None;
        self.backtest_interval = KlineInterval::OneHour;
        cx.notify();
    }

    fn close_backtest_modal(&mut self, cx: &mut Context<Self>) {
        self.backtest_strategy = None;
        self.backtest_loading = false;
        self.backtest_result = None;
        self.backtest_error = None;
        cx.notify();
    }

    fn run_backtest(&mut self, cx: &mut Context<Self>) {
        let Some(strategy) = self.backtest_strategy.clone() else {
            return;
        };
        let Some(gateway) = self.gateway.clone() else {
            self.backtest_error = Some("请先连接服务".to_owned());
            cx.notify();
            return;
        };
        let parse_date = |raw: &str, end_of_day: bool| -> Option<chrono::DateTime<Utc>> {
            let date = NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d").ok()?;
            let time = if end_of_day {
                date.and_hms_opt(23, 59, 59)?
            } else {
                date.and_hms_opt(0, 0, 0)?
            };
            Some(time.and_utc())
        };
        let start_raw = self.backtest_start_date.read(cx).value().to_string();
        let end_raw = self.backtest_end_date.read(cx).value().to_string();
        let Some(start_time) = parse_date(&start_raw, false) else {
            self.backtest_error = Some("开始日期格式应为 YYYY-MM-DD".to_owned());
            cx.notify();
            return;
        };
        let Some(end_time) = parse_date(&end_raw, true) else {
            self.backtest_error = Some("结束日期格式应为 YYYY-MM-DD".to_owned());
            cx.notify();
            return;
        };
        let Ok(initial_capital) = Decimal::from_str(self.backtest_capital.read(cx).value().trim())
        else {
            self.backtest_error = Some("初始资金格式无效".to_owned());
            cx.notify();
            return;
        };
        let Ok(fee_pct) = Decimal::from_str(self.backtest_fee.read(cx).value().trim()) else {
            self.backtest_error = Some("手续费率格式无效".to_owned());
            cx.notify();
            return;
        };
        let Ok(slippage_pct) = Decimal::from_str(self.backtest_slippage.read(cx).value().trim())
        else {
            self.backtest_error = Some("滑点率格式无效".to_owned());
            cx.notify();
            return;
        };
        let Ok(position_ratio) =
            Decimal::from_str(self.backtest_position_ratio.read(cx).value().trim())
        else {
            self.backtest_error = Some("仓位比例格式无效".to_owned());
            cx.notify();
            return;
        };
        let request = CreateBacktestRequest {
            strategy_id: strategy.id,
            interval: self.backtest_interval,
            start_time,
            end_time,
            initial_capital,
            fee_rate: fee_pct / Decimal::from(100),
            slippage_rate: slippage_pct / Decimal::from(100),
            position_ratio,
        };
        self.backtest_loading = true;
        self.backtest_result = None;
        self.backtest_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.run_backtest(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    panel.backtest_loading = false;
                    match result {
                        Ok(response) => {
                            panel.backtest_result = Some(response);
                            panel.backtest_error = None;
                        }
                        Err(error) => {
                            panel.backtest_result = None;
                            panel.backtest_error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn backtest_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(strategy) = &self.backtest_strategy else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let mut card = v_flex()
            .w(px(760.))
            .max_h(px(760.))
            .gap_3()
            .p_5()
            .rounded_md()
            .border_1()
            .border_color(border)
            .bg(cx.theme().background)
            .id("backtest-modal-scroll")
            .overflow_y_scroll()
            .child(
                div()
                    .text_lg()
                    .child(format!("策略回测 · {}", strategy.name)),
            )
            .child(div().text_xs().text_color(muted).child(format!(
                "类型 {} · 交易对 {} · 币安现货 · 只做多",
                strategy.strategy_type, strategy.symbol
            )))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("backtest-interval-1h")
                            .small()
                            .label("1小时")
                            .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                                this.backtest_interval = KlineInterval::OneHour;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("backtest-interval-1d")
                            .small()
                            .label("1日")
                            .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                                this.backtest_interval = KlineInterval::OneDay;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("当前周期：{}", self.backtest_interval.label())),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.backtest_start_date)
                                .small()
                                .aria_label("开始日期"),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Input::new(&self.backtest_end_date)
                                .small()
                                .aria_label("结束日期"),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.backtest_capital)
                                .small()
                                .aria_label("初始资金"),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Input::new(&self.backtest_fee)
                                .small()
                                .aria_label("手续费率"),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Input::new(&self.backtest_slippage)
                                .small()
                                .aria_label("滑点率"),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Input::new(&self.backtest_position_ratio)
                                .small()
                                .aria_label("仓位比例"),
                        ),
                    ),
            );
        if self.backtest_loading {
            card = card.child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child("正在执行回测，请稍候..."),
            );
        }
        if let Some(error) = &self.backtest_error {
            card = card.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error.clone()),
            );
        }
        if let Some(result) = &self.backtest_result {
            let metrics = &result.metrics;
            card = card.child(div().h(px(1.)).w_full().bg(border)).child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .child(format!("最终权益 {}", format_decimal(metrics.final_equity)))
                    .child(format!(
                        "总收益率 {}%",
                        format_decimal(metrics.total_return_pct)
                    ))
                    .child(format!(
                        "最大回撤 {}%",
                        format_decimal(metrics.max_drawdown_pct)
                    ))
                    .child(format!("胜率 {}%", format_decimal(metrics.win_rate_pct)))
                    .child(format!("交易次数 {}", metrics.trade_count)),
            );
            if result.equity.len() >= 2 {
                let equities: Vec<f32> = result
                    .equity
                    .iter()
                    .map(|point| point.equity.to_f32().unwrap_or_default())
                    .collect();
                let curve_color = cx.theme().chart_bullish;
                card = card.child(
                    div().h(px(120.)).w_full().child(
                        canvas(
                            move |_, _, _| (),
                            move |bounds, (), window, _| {
                                paint_equity_curve(&bounds, &equities, border, curve_color, window);
                            },
                        )
                        .size_full(),
                    ),
                );
            }
            card = card.child(div().text_xs().text_color(muted).child("交易明细"));
            for trade in result.trades.iter().take(10) {
                card = card.child(div().text_xs().child(format!(
                    "{} -> {}  开 {} 平 {}  数量 {}  PnL {} ({}%)",
                    trade.entry_time.format("%m-%d %H:%M"),
                    trade.exit_time.format("%m-%d %H:%M"),
                    format_decimal(trade.entry_price),
                    format_decimal(trade.exit_price),
                    format_decimal(trade.quantity),
                    format_decimal(trade.pnl),
                    format_decimal(trade.return_pct),
                )));
            }
        }
        card = card.child(
            h_flex()
                .w_full()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("close-backtest")
                        .small()
                        .label("关闭")
                        .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                            this.close_backtest_modal(cx);
                        })),
                )
                .child(
                    Button::new("run-backtest")
                        .primary()
                        .small()
                        .label("开始回测")
                        .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                            this.run_backtest(cx);
                        })),
                ),
        );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(card)
            .into_any_element()
    }

    fn form_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .child(
                div()
                    .w(px(130.))
                    .child(Input::new(&self.name).small().aria_label("策略名称")),
            )
            .child(
                div().w(px(110.)).child(
                    Input::new(&self.strategy_type)
                        .small()
                        .aria_label("策略类型"),
                ),
            )
            .child(
                div()
                    .w(px(120.))
                    .child(Input::new(&self.symbol).small().aria_label("策略币对")),
            )
            .child(
                div()
                    .w(px(230.))
                    .child(Input::new(&self.parameters).small().aria_label("策略参数")),
            )
            .child(
                Button::new("submit-strategy")
                    .primary()
                    .small()
                    .label("新建策略")
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        this.submit(cx);
                    })),
            )
    }

    fn strategy_edit_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.text();
        let status_color = if self.status.is_error() {
            cx.theme().danger
        } else {
            cx.theme().muted_foreground
        };

        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(
                v_flex()
                    .w(px(620.))
                    .gap_3()
                    .p_5()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .child(div().text_lg().child("策略参数编辑"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("修改策略信息与参数值，保存后更新策略实例。"),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("策略名称"),
                            )
                            .child(Input::new(&self.edit_name).small().aria_label("策略名称")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("策略类型（不可修改）"),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(self.editing_strategy_type.clone()),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("策略币对"),
                                    )
                                    .child(
                                        Input::new(&self.edit_symbol)
                                            .small()
                                            .aria_label("策略币对"),
                                    ),
                            ),
                    )
                    .child({
                        let param_rows: Vec<AnyElement> =
                            self.edit_param_rows
                                .iter()
                                .map(|row| {
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .w(px(160.))
                                                .flex_none()
                                                .text_sm()
                                                .child(row.key.clone()),
                                        )
                                        .child(div().text_sm().child(":"))
                                        .child(div().flex_1().min_w_0().child(
                                            Input::new(&row.value).small().aria_label("参数值"),
                                        ))
                                        .into_any_element()
                                })
                                .collect();
                        let mut param_list = v_flex().gap_2().children(param_rows);
                        if self.edit_param_rows.is_empty() {
                            param_list = param_list.child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("当前没有策略参数。"),
                            );
                        }
                        v_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("策略参数（由策略模板定义，仅可修改参数值）"),
                            )
                            .child(param_list)
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().text_color(status_color).child(status))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("cancel-strategy-edit")
                                            .small()
                                            .label("取消")
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, _: &mut Window, cx| {
                                                    this.close_edit_modal(cx);
                                                },
                                            )),
                                    )
                                    .child(
                                        Button::new("save-strategy-edit")
                                            .primary()
                                            .small()
                                            .label("保存修改")
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, _: &mut Window, cx| {
                                                    this.submit_update(cx);
                                                },
                                            )),
                                    ),
                            ),
                    ),
            )
    }

    fn pagination_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pagination = self.pagination;
        pagination_controls(
            "strategy",
            pagination.page(),
            pagination.total(),
            PAGE_SIZE,
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                if let Some(page) = this.pagination.prev_page() {
                    this.load_page(page, cx);
                }
            }),
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                if let Some(page) = this.pagination.next_page(PAGE_SIZE) {
                    this.load_page(page, cx);
                }
            }),
        )
    }
}

impl Render for StrategyPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.gateway.is_some();
        let status = self.status.text();
        let is_error = self.status.is_error();

        let mut root = v_flex().relative().size_full().px_4().pt_2().pb_4().gap_3();
        if connected {
            let border = cx.theme().border;
            root = root.child(self.form_bar(cx)).child(paginated_table(
                &self.table,
                self.pagination_bar(cx),
                border,
            ));
        } else {
            root = root.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(cx.theme().muted_foreground)
                    .child("请先连接服务"),
            );
        }

        root = root.child(
            div()
                .text_sm()
                .text_color(if is_error {
                    cx.theme().danger
                } else {
                    cx.theme().muted_foreground
                })
                .child(status),
        );
        if self.editing.is_some() {
            root = root.child(self.strategy_edit_modal(cx));
        }
        if self.backtest_strategy.is_some() {
            root = root.child(self.backtest_modal(cx));
        }
        root
    }
}

fn format_decimal(value: Decimal) -> String {
    format!("{:.2}", value.round_dp(2))
}

fn paint_equity_curve(
    bounds: &Bounds<Pixels>,
    values: &[f32],
    border: Hsla,
    color: Hsla,
    window: &mut Window,
) {
    if values.len() < 2 {
        return;
    }
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    let min_value = values.iter().copied().fold(f32::MAX, f32::min);
    let max_value = values.iter().copied().fold(f32::MIN, f32::max);
    let span = (max_value - min_value).max(1e-6);
    let y_of = |value: f32| top + 4.0 + (max_value - value) / span * (height - 8.0);
    window.paint_quad(fill(
        Bounds {
            origin: point(px(left), px(top + height - 0.5)),
            size: size(px(width), px(1.0)),
        },
        border,
    ));
    let mut builder = PathBuilder::stroke(px(1.5));
    for (index, value) in values.iter().enumerate() {
        let x = left + index as f32 / (values.len() - 1) as f32 * width;
        let pt = point(px(x), px(y_of(*value)));
        if index == 0 {
            builder.move_to(pt);
        } else {
            builder.line_to(pt);
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}
