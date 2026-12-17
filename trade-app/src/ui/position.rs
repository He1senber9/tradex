//! 持仓管理面板。
//!
//! 展示分页持仓列表，支持新建、编辑数量和成本价、软删除持仓。所有网络调用均
//! 通过 [`Context::spawn`] 在后台执行器中运行。

use std::{str::FromStr, sync::Arc};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use trade_core::models::position::{
    CreatePositionRequest, PositionResponse, UpdatePositionRequest,
};

use crate::gateway::Gateway;
use crate::ui::PanelStatus;

const PAGE_SIZE: u32 = 10;

struct PositionRows {
    rows: Vec<PositionResponse>,
    owner: WeakEntity<PositionPanel>,
}

impl TableDelegate for PositionRows {
    fn columns_count(&self, _: &App) -> usize {
        8
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        match col {
            0 => Column::new("user_id", "用户 ID").width(px(180.)),
            1 => Column::new("symbol", "代码").width(px(85.)),
            2 => Column::new("quantity", "数量").width(px(75.)),
            3 => Column::new("avg_cost", "成本价").width(px(85.)),
            4 => Column::new("market_price", "当前价").width(px(85.)),
            5 => Column::new("market_value", "市值").width(px(100.)),
            6 => Column::new("unrealized_pnl", "浮动盈亏").width(px(100.)),
            _ => Column::new("actions", "操作").width(px(140.)),
        }
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        let position = &self.rows[row];
        match col {
            0 => Some(position.user_id.to_string().into()),
            1 => Some(position.symbol.clone().into()),
            2 => Some(position.quantity.to_string().into()),
            3 => Some(position.avg_cost.to_string().into()),
            4 => Some(
                position
                    .market_price
                    .map_or_else(|| "—".to_owned(), |price| price.to_string())
                    .into(),
            ),
            5 => Some(
                position
                    .market_value
                    .map_or_else(|| "—".to_owned(), |value| value.to_string())
                    .into(),
            ),
            6 => Some(
                position
                    .unrealized_pnl
                    .map_or_else(|| "—".to_owned(), |pnl| pnl.to_string())
                    .into(),
            ),
            7 => Some("编辑 / 删除".into()),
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
        if col == 7 {
            let id = self.rows[row].id;
            let edit_owner = self.owner.clone();
            let delete_owner = self.owner.clone();
            return h_flex()
                .gap_1()
                .child(
                    Button::new(("edit-position", row))
                        .xsmall()
                        .label("编辑")
                        .on_click(cx.listener(
                            move |_, _: &ClickEvent, window: &mut Window, cx| {
                                if let Some(owner) = edit_owner.upgrade() {
                                    owner.update(cx, |panel, cx| {
                                        panel.start_edit(id, window, cx);
                                    });
                                }
                            },
                        )),
                )
                .child(
                    Button::new(("delete-position", row))
                        .danger()
                        .xsmall()
                        .label("删除")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| {
                            if let Some(owner) = delete_owner.upgrade() {
                                owner.update(cx, |panel, cx| panel.delete_position(id, cx));
                            }
                        })),
                )
                .into_any_element();
        }
        div().into_any_element()
    }
}

/// 持仓管理视图。
pub struct PositionPanel {
    user_id: Entity<InputState>,
    symbol: Entity<InputState>,
    quantity: Entity<InputState>,
    avg_cost: Entity<InputState>,
    filter_user_id: Entity<InputState>,
    gateway: Option<Arc<dyn Gateway>>,
    table: Entity<TableState<PositionRows>>,
    page: u32,
    total: i64,
    active_user: Option<Uuid>,
    editing: Option<Uuid>,
    status: PanelStatus,
}

impl PositionPanel {
    /// 创建持仓面板及输入框、表格实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let user_id = cx.new(|cx| InputState::new(window, cx).placeholder("用户 UUID"));
        let symbol = cx.new(|cx| InputState::new(window, cx).placeholder("代码，如 AAPL"));
        let quantity = cx.new(|cx| InputState::new(window, cx).placeholder("数量"));
        let avg_cost = cx.new(|cx| InputState::new(window, cx).placeholder("成本价"));
        let filter_user_id =
            cx.new(|cx| InputState::new(window, cx).placeholder("按用户 UUID 筛选"));
        let owner = cx.weak_entity();
        let table = cx.new(|cx| {
            let delegate = PositionRows {
                rows: Vec::new(),
                owner,
            };
            TableState::new(delegate, window, cx)
        });

        Self {
            user_id,
            symbol,
            quantity,
            avg_cost,
            filter_user_id,
            gateway: None,
            table,
            page: 1,
            total: 0,
            active_user: None,
            editing: None,
            status: PanelStatus::Disconnected,
        }
    }

    /// 接收根视图建立或清除的网关连接。
    pub fn set_gateway(&mut self, gateway: Option<Arc<dyn Gateway>>, cx: &mut Context<Self>) {
        self.gateway = gateway;
        self.page = 1;
        self.total = 0;
        self.active_user = None;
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
        self.page = page;
        let user_filter = self.active_user;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.list_positions(page, PAGE_SIZE, user_filter) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(position_page) => {
                            panel.total = position_page.total;
                            panel.table.update(cx, |table, cx| {
                                table.delegate_mut().rows = position_page.items;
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

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let raw = self.filter_user_id.read(cx).value().trim().to_owned();
        if raw.is_empty() {
            self.active_user = None;
        } else {
            let Ok(id) = Uuid::parse_str(&raw) else {
                self.status = PanelStatus::Error("筛选用户 ID 必须是合法 UUID".to_owned());
                cx.notify();
                return;
            };
            self.active_user = Some(id);
        }
        self.load_page(1, cx);
    }

    fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_user = None;
        self.filter_user_id
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.load_page(1, cx);
    }

    fn start_edit(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(position) = self
            .table
            .read(cx)
            .delegate()
            .rows
            .iter()
            .find(|position| position.id == id)
            .cloned()
        else {
            return;
        };

        self.editing = Some(id);
        self.user_id.update(cx, |state, cx| {
            state.set_value(position.user_id.to_string(), window, cx);
        });
        self.symbol
            .update(cx, |state, cx| state.set_value(position.symbol, window, cx));
        self.quantity.update(cx, |state, cx| {
            state.set_value(position.quantity.to_string(), window, cx);
        });
        self.avg_cost.update(cx, |state, cx| {
            state.set_value(position.avg_cost.to_string(), window, cx);
        });
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        for input in [&self.user_id, &self.symbol, &self.quantity, &self.avg_cost] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let user_id_text = self.user_id.read(cx).value().trim().to_owned();
        let symbol = self.symbol.read(cx).value().trim().to_owned();
        let quantity_text = self.quantity.read(cx).value().trim().to_owned();
        let avg_cost_text = self.avg_cost.read(cx).value().trim().to_owned();

        let Ok(quantity) = quantity_text.parse::<i64>() else {
            self.status = PanelStatus::Error("数量必须是整数".to_owned());
            cx.notify();
            return;
        };
        let Ok(avg_cost) = Decimal::from_str(&avg_cost_text) else {
            self.status = PanelStatus::Error("成本价格式无效".to_owned());
            cx.notify();
            return;
        };

        if let Some(id) = self.editing {
            let request = UpdatePositionRequest {
                quantity: Some(quantity),
                avg_cost: Some(avg_cost),
            };
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { gateway.update_position(id, request) })
                    .await;
                if let Some(this) = this.upgrade() {
                    this.update(cx, |panel, cx| match result {
                        Ok(_) => {
                            panel.editing = None;
                            panel.load_page(panel.page, cx);
                        }
                        Err(error) => {
                            panel.status = PanelStatus::Error(error.to_string());
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
            return;
        }

        let Ok(user_id) = Uuid::parse_str(&user_id_text) else {
            self.status = PanelStatus::Error("用户 ID 必须是合法 UUID".to_owned());
            cx.notify();
            return;
        };
        if symbol.is_empty() {
            self.status = PanelStatus::Error("交易代码不能为空".to_owned());
            cx.notify();
            return;
        }
        let request = CreatePositionRequest {
            user_id,
            symbol,
            quantity,
            avg_cost,
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.create_position(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => panel.load_page(panel.page, cx),
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn delete_position(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.delete_position(id) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(()) => panel.load_page(panel.page, cx),
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn filter_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .items_center()
            .child(
                div().w(px(230.)).child(
                    Input::new(&self.filter_user_id)
                        .small()
                        .aria_label("按用户筛选"),
                ),
            )
            .child(
                Button::new("position-filter")
                    .small()
                    .label("筛选")
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        this.apply_filter(cx);
                    })),
            )
            .child(
                Button::new("position-filter-clear")
                    .small()
                    .label("清除筛选")
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, window: &mut Window, cx| {
                            this.clear_filter(window, cx);
                        }),
                    ),
            )
    }

    fn form_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.editing.is_some();
        let mut bar = h_flex()
            .gap_2()
            .child(
                div()
                    .w(px(210.))
                    .child(Input::new(&self.user_id).small().aria_label("用户 ID")),
            )
            .child(
                div()
                    .w(px(110.))
                    .child(Input::new(&self.symbol).small().aria_label("交易代码")),
            )
            .child(
                div()
                    .w(px(100.))
                    .child(Input::new(&self.quantity).small().aria_label("数量")),
            )
            .child(
                div()
                    .w(px(110.))
                    .child(Input::new(&self.avg_cost).small().aria_label("成本价")),
            )
            .child(
                Button::new("submit-position")
                    .primary()
                    .small()
                    .label(if editing {
                        "保存修改"
                    } else {
                        "新建持仓"
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        this.submit(cx);
                    })),
            );
        if editing {
            bar = bar.child(
                Button::new("cancel-position")
                    .small()
                    .label("取消")
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, window: &mut Window, cx| {
                            this.cancel_edit(window, cx);
                        }),
                    ),
            );
        }
        bar
    }

    fn pagination_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_prev = self.page > 1;
        let has_next = i64::from(self.page) * i64::from(PAGE_SIZE) < self.total;

        h_flex()
            .gap_2()
            .child(
                Button::new("position-prev")
                    .small()
                    .label("上一页")
                    .disabled(!has_prev)
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        if this.page > 1 {
                            let page = this.page - 1;
                            this.load_page(page, cx);
                        }
                    })),
            )
            .child(
                div()
                    .text_sm()
                    .child(format!("第 {} 页 · 共 {} 条", self.page, self.total)),
            )
            .child(
                Button::new("position-next")
                    .small()
                    .label("下一页")
                    .disabled(!has_next)
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        let page = this.page + 1;
                        this.load_page(page, cx);
                    })),
            )
    }
}

impl Render for PositionPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.gateway.is_some();
        let status = self.status.text();
        let is_error = self.status.is_error();

        let mut root = v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .child(self.filter_bar(cx))
            .child(self.form_bar(cx));
        if connected {
            root = root
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(DataTable::new(&self.table).stripe(true)),
                )
                .child(self.pagination_bar(cx));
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

        root.child(
            div()
                .text_sm()
                .text_color(if is_error {
                    cx.theme().danger
                } else {
                    cx.theme().muted_foreground
                })
                .child(status),
        )
    }
}
