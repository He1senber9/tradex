//! 行情报价面板。
//!
//! 展示分页行情列表，支持新建、编辑和删除报价。所有网络调用均通过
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

use trade_core::models::market::{
    CreateMarketQuoteRequest, MarketQuoteResponse, UpdateMarketQuoteRequest,
};

use crate::gateway::Gateway;
use crate::ui::PanelStatus;

const PAGE_SIZE: u32 = 10;

struct MarketRows {
    rows: Vec<MarketQuoteResponse>,
    owner: WeakEntity<MarketPanel>,
}

impl TableDelegate for MarketRows {
    fn columns_count(&self, _: &App) -> usize {
        6
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        match col {
            0 => Column::new("symbol", "代码").width(px(110.)),
            1 => Column::new("name", "名称").width(px(150.)),
            2 => Column::new("price", "最新价").width(px(110.)),
            3 => Column::new("change_percent", "涨跌幅").width(px(100.)),
            4 => Column::new("updated_at", "更新时间").width(px(190.)),
            _ => Column::new("actions", "操作").width(px(150.)),
        }
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        let quote = &self.rows[row];
        match col {
            0 => Some(quote.symbol.clone().into()),
            1 => Some(quote.name.clone().into()),
            2 => Some(quote.price.to_string().into()),
            3 => Some(format!("{}%", quote.change_percent).into()),
            4 => Some(quote.updated_at.to_rfc3339().into()),
            5 => Some("编辑 / 删除".into()),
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
        if col == 5 {
            let id = self.rows[row].id;
            let edit_owner = self.owner.clone();
            let delete_owner = self.owner.clone();
            return h_flex()
                .gap_1()
                .child(
                    Button::new(("edit-market", row))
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
                    Button::new(("delete-market", row))
                        .danger()
                        .xsmall()
                        .label("删除")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| {
                            if let Some(owner) = delete_owner.upgrade() {
                                owner.update(cx, |panel, cx| panel.delete_quote(id, cx));
                            }
                        })),
                )
                .into_any_element();
        }
        div().into_any_element()
    }
}

/// 行情报价管理视图。
pub struct MarketPanel {
    symbol: Entity<InputState>,
    name: Entity<InputState>,
    price: Entity<InputState>,
    change_percent: Entity<InputState>,
    gateway: Option<Arc<dyn Gateway>>,
    table: Entity<TableState<MarketRows>>,
    page: u32,
    total: i64,
    editing: Option<Uuid>,
    status: PanelStatus,
}

impl MarketPanel {
    /// 创建行情面板及输入框、表格实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let symbol = cx.new(|cx| InputState::new(window, cx).placeholder("代码，如 AAPL"));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("名称"));
        let price = cx.new(|cx| InputState::new(window, cx).placeholder("最新价"));
        let change_percent = cx.new(|cx| InputState::new(window, cx).placeholder("涨跌幅 %"));
        let owner = cx.weak_entity();
        let table = cx.new(|cx| {
            let delegate = MarketRows {
                rows: Vec::new(),
                owner,
            };
            TableState::new(delegate, window, cx)
        });

        Self {
            symbol,
            name,
            price,
            change_percent,
            gateway: None,
            table,
            page: 1,
            total: 0,
            editing: None,
            status: PanelStatus::Disconnected,
        }
    }

    /// 接收根视图建立或清除的网关连接。
    pub fn set_gateway(&mut self, gateway: Option<Arc<dyn Gateway>>, cx: &mut Context<Self>) {
        self.gateway = gateway;
        self.page = 1;
        self.total = 0;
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
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.list_market_quotes(page, PAGE_SIZE) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(quote_page) => {
                            panel.total = quote_page.total;
                            panel.table.update(cx, |table, cx| {
                                table.delegate_mut().rows = quote_page.items;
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

    fn start_edit(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(quote) = self
            .table
            .read(cx)
            .delegate()
            .rows
            .iter()
            .find(|quote| quote.id == id)
            .cloned()
        else {
            return;
        };

        self.editing = Some(id);
        self.symbol
            .update(cx, |state, cx| state.set_value(quote.symbol, window, cx));
        self.name
            .update(cx, |state, cx| state.set_value(quote.name, window, cx));
        self.price.update(cx, |state, cx| {
            state.set_value(quote.price.to_string(), window, cx);
        });
        self.change_percent.update(cx, |state, cx| {
            state.set_value(quote.change_percent.to_string(), window, cx);
        });
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        for input in [&self.symbol, &self.name, &self.price, &self.change_percent] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let symbol = self.symbol.read(cx).value().trim().to_owned();
        let name = self.name.read(cx).value().trim().to_owned();
        let price_text = self.price.read(cx).value().trim().to_owned();
        let change_text = self.change_percent.read(cx).value().trim().to_owned();

        let Ok(price) = Decimal::from_str(&price_text) else {
            self.status = PanelStatus::Error("最新价格式无效".to_owned());
            cx.notify();
            return;
        };
        let Ok(change_percent) = Decimal::from_str(&change_text) else {
            self.status = PanelStatus::Error("涨跌幅格式无效".to_owned());
            cx.notify();
            return;
        };
        if name.is_empty() {
            self.status = PanelStatus::Error("名称不能为空".to_owned());
            cx.notify();
            return;
        }

        if let Some(id) = self.editing {
            let request = UpdateMarketQuoteRequest {
                name: Some(name),
                price: Some(price),
                change_percent: Some(change_percent),
            };
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { gateway.update_market_quote(id, request) })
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

        if symbol.is_empty() {
            self.status = PanelStatus::Error("交易代码不能为空".to_owned());
            cx.notify();
            return;
        }
        let request = CreateMarketQuoteRequest {
            symbol,
            name,
            price,
            change_percent,
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.create_market_quote(request) })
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

    fn delete_quote(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.delete_market_quote(id) })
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
        let editing = self.editing.is_some();
        let mut bar = h_flex()
            .gap_2()
            .child(
                div()
                    .w(px(130.))
                    .child(Input::new(&self.symbol).small().aria_label("交易代码")),
            )
            .child(
                div()
                    .w(px(150.))
                    .child(Input::new(&self.name).small().aria_label("名称")),
            )
            .child(
                div()
                    .w(px(110.))
                    .child(Input::new(&self.price).small().aria_label("最新价")),
            )
            .child(
                div().w(px(110.)).child(
                    Input::new(&self.change_percent)
                        .small()
                        .aria_label("涨跌幅"),
                ),
            )
            .child(
                Button::new("submit-market")
                    .primary()
                    .small()
                    .label(if editing {
                        "保存修改"
                    } else {
                        "新建报价"
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        this.submit(cx);
                    })),
            );
        if editing {
            bar = bar.child(Button::new("cancel-market").small().label("取消").on_click(
                cx.listener(|this, _: &ClickEvent, window: &mut Window, cx| {
                    this.cancel_edit(window, cx);
                }),
            ));
        }
        bar
    }

    fn pagination_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_prev = self.page > 1;
        let has_next = i64::from(self.page) * i64::from(PAGE_SIZE) < self.total;

        h_flex()
            .gap_2()
            .child(
                Button::new("market-prev")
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
                Button::new("market-next")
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

impl Render for MarketPanel {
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
