//! 委托单管理面板。
//!
//! 展示分页委托列表，支持新建委托、标记成交、撤单和删除。所有网络调用均通过
//! [`Context::spawn`] 在后台执行器中运行。

use std::{str::FromStr, sync::Arc};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use trade_core::models::order::{
    CreateOrderRequest, OrderResponse, OrderSide, OrderStatus, UpdateOrderRequest,
};

use crate::gateway::Gateway;
use crate::ui::PanelStatus;

const PAGE_SIZE: u32 = 10;

fn side_label(side: OrderSide) -> &'static str {
    match side {
        OrderSide::Buy => "买入",
        OrderSide::Sell => "卖出",
    }
}

fn status_label(status: OrderStatus) -> &'static str {
    match status {
        OrderStatus::Pending => "待成交",
        OrderStatus::Filled => "已成交",
        OrderStatus::Cancelled => "已撤单",
    }
}

struct OrderRows {
    rows: Vec<OrderResponse>,
    owner: WeakEntity<OrderPanel>,
}

impl TableDelegate for OrderRows {
    fn columns_count(&self, _: &App) -> usize {
        7
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        match col {
            0 => Column::new("user_id", "用户 ID").width(px(180.)),
            1 => Column::new("symbol", "代码").width(px(85.)),
            2 => Column::new("side", "方向").width(px(70.)),
            3 => Column::new("quantity", "数量").width(px(75.)),
            4 => Column::new("price", "委托价").width(px(90.)),
            5 => Column::new("status", "状态").width(px(85.)),
            _ => Column::new("actions", "操作").width(px(190.)),
        }
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        let order = &self.rows[row];
        match col {
            0 => Some(order.user_id.to_string().into()),
            1 => Some(order.symbol.clone().into()),
            2 => Some(side_label(order.side).into()),
            3 => Some(order.quantity.to_string().into()),
            4 => Some(order.price.to_string().into()),
            5 => Some(status_label(order.status).into()),
            6 => Some("成交 / 撤单 / 删除".into()),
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
        if col != 6 {
            return div().into_any_element();
        }

        let id = self.rows[row].id;
        let status = self.rows[row].status;
        let fill_owner = self.owner.clone();
        let cancel_owner = self.owner.clone();
        let delete_owner = self.owner.clone();

        let mut actions = h_flex().gap_1();
        if status == OrderStatus::Pending {
            actions = actions
                .child(
                    Button::new(("fill-order", row))
                        .primary()
                        .xsmall()
                        .label("成交")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| {
                            if let Some(owner) = fill_owner.upgrade() {
                                owner.update(cx, |panel, cx| {
                                    panel.update_status(id, OrderStatus::Filled, cx);
                                });
                            }
                        })),
                )
                .child(
                    Button::new(("cancel-order", row))
                        .xsmall()
                        .label("撤单")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| {
                            if let Some(owner) = cancel_owner.upgrade() {
                                owner.update(cx, |panel, cx| {
                                    panel.update_status(id, OrderStatus::Cancelled, cx);
                                });
                            }
                        })),
                );
        }
        actions
            .child(
                Button::new(("delete-order", row))
                    .danger()
                    .xsmall()
                    .label("删除")
                    .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| {
                        if let Some(owner) = delete_owner.upgrade() {
                            owner.update(cx, |panel, cx| panel.delete_order(id, cx));
                        }
                    })),
            )
            .into_any_element()
    }
}

/// 委托单管理视图。
pub struct OrderPanel {
    user_id: Entity<InputState>,
    symbol: Entity<InputState>,
    side: Entity<InputState>,
    quantity: Entity<InputState>,
    price: Entity<InputState>,
    gateway: Option<Arc<dyn Gateway>>,
    table: Entity<TableState<OrderRows>>,
    page: u32,
    total: i64,
    status: PanelStatus,
}

impl OrderPanel {
    /// 创建委托单面板及输入框、表格实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let user_id = cx.new(|cx| InputState::new(window, cx).placeholder("用户 UUID"));
        let symbol = cx.new(|cx| InputState::new(window, cx).placeholder("代码，如 AAPL"));
        let side = cx.new(|cx| InputState::new(window, cx).placeholder("方向 buy/sell"));
        let quantity = cx.new(|cx| InputState::new(window, cx).placeholder("数量"));
        let price = cx.new(|cx| InputState::new(window, cx).placeholder("委托价"));
        let owner = cx.weak_entity();
        let table = cx.new(|cx| {
            let delegate = OrderRows {
                rows: Vec::new(),
                owner,
            };
            TableState::new(delegate, window, cx)
        });

        Self {
            user_id,
            symbol,
            side,
            quantity,
            price,
            gateway: None,
            table,
            page: 1,
            total: 0,
            status: PanelStatus::Disconnected,
        }
    }

    /// 接收根视图建立或清除的网关连接。
    pub fn set_gateway(&mut self, gateway: Option<Arc<dyn Gateway>>, cx: &mut Context<Self>) {
        self.gateway = gateway;
        self.page = 1;
        self.total = 0;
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
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.list_orders(page, PAGE_SIZE, None, None) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(order_page) => {
                            panel.total = order_page.total;
                            panel.table.update(cx, |table, cx| {
                                table.delegate_mut().rows = order_page.items;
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

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let user_id_text = self.user_id.read(cx).value().trim().to_owned();
        let symbol = self.symbol.read(cx).value().trim().to_owned();
        let side_text = self.side.read(cx).value().trim().to_ascii_lowercase();
        let quantity_text = self.quantity.read(cx).value().trim().to_owned();
        let price_text = self.price.read(cx).value().trim().to_owned();

        let Ok(user_id) = Uuid::parse_str(&user_id_text) else {
            self.status = PanelStatus::Error("用户 ID 必须是合法 UUID".to_owned());
            cx.notify();
            return;
        };
        let side = match side_text.as_str() {
            "buy" => OrderSide::Buy,
            "sell" => OrderSide::Sell,
            _ => {
                self.status = PanelStatus::Error("方向必须是 buy 或 sell".to_owned());
                cx.notify();
                return;
            }
        };
        let Ok(quantity) = quantity_text.parse::<i64>() else {
            self.status = PanelStatus::Error("数量必须是整数".to_owned());
            cx.notify();
            return;
        };
        let Ok(price) = Decimal::from_str(&price_text) else {
            self.status = PanelStatus::Error("委托价格式无效".to_owned());
            cx.notify();
            return;
        };
        if symbol.is_empty() {
            self.status = PanelStatus::Error("交易代码不能为空".to_owned());
            cx.notify();
            return;
        }

        let request = CreateOrderRequest {
            user_id,
            symbol,
            side,
            quantity,
            price,
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.create_order(request) })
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

    fn update_status(&mut self, id: Uuid, status: OrderStatus, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let request = UpdateOrderRequest { status };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.update_order(id, request) })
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

    fn delete_order(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.delete_order(id) })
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

    fn form_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .child(
                div()
                    .w(px(190.))
                    .child(Input::new(&self.user_id).small().aria_label("用户 ID")),
            )
            .child(
                div()
                    .w(px(100.))
                    .child(Input::new(&self.symbol).small().aria_label("交易代码")),
            )
            .child(
                div()
                    .w(px(95.))
                    .child(Input::new(&self.side).small().aria_label("方向")),
            )
            .child(
                div()
                    .w(px(80.))
                    .child(Input::new(&self.quantity).small().aria_label("数量")),
            )
            .child(
                div()
                    .w(px(90.))
                    .child(Input::new(&self.price).small().aria_label("委托价")),
            )
            .child(
                Button::new("submit-order")
                    .primary()
                    .small()
                    .label("新建委托")
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        this.submit(cx);
                    })),
            )
    }

    fn pagination_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_prev = self.page > 1;
        let has_next = i64::from(self.page) * i64::from(PAGE_SIZE) < self.total;

        h_flex()
            .gap_2()
            .child(
                Button::new("order-prev")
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
                Button::new("order-next")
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

impl Render for OrderPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.gateway.is_some();
        let status = self.status.text();
        let is_error = self.status.is_error();

        let mut root = v_flex().size_full().p_4().gap_3().child(self.form_bar(cx));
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
