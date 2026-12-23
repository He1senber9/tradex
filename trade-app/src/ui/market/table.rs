//! 行情报价分页表格的数据代理。
//!
//! 只负责列定义、单元格文案与行内操作按钮，不直接执行网络请求。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::*;

use trade_contract::models::market::MarketQuoteResponse;

use super::MarketPanel;

pub(super) struct MarketRows {
    pub(super) rows: Vec<MarketQuoteResponse>,
    pub(super) owner: WeakEntity<MarketPanel>,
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
        self.cell_label(row, col, cx).map_or_else(
            || div().into_any_element(),
            |label| div().child(label).into_any_element(),
        )
    }
}
