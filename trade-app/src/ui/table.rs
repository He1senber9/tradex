//! 表格与分页组合组件。
//!
//! 分页栏作为表格卡片的一部分渲染在表格底部，而不是页面级独立元素；没有表格的
//! 页面不会出现分页栏。

use gpui_kit::component::button::Button;
use gpui_kit::component::table::{DataTable, TableDelegate, TableState};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

/// 渲染带底部分页栏的表格卡片。
pub(crate) fn paginated_table<T: TableDelegate>(
    table: &Entity<TableState<T>>,
    pagination: impl IntoElement,
    border: Hsla,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_h_0()
        .border_1()
        .border_color(border)
        .rounded_md()
        .overflow_hidden()
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(DataTable::new(table).stripe(true).bordered(false)),
        )
        .child(
            div()
                .w_full()
                .px_2()
                .py_1()
                .border_t_1()
                .border_color(border)
                .child(pagination),
        )
}

/// 可复用的分页栏：统一上一页 / 页码信息 / 下一页布局与禁用逻辑。
pub(crate) fn pagination_controls(
    id_prefix: &'static str,
    page: u32,
    total: i64,
    page_size: u32,
    on_prev: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_next: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let has_prev = page > 1;
    let has_next = i64::from(page) * i64::from(page_size) < total;
    h_flex()
        .gap_2()
        .child(
            Button::new(format!("{id_prefix}-prev"))
                .small()
                .label("上一页")
                .disabled(!has_prev)
                .on_click(on_prev),
        )
        .child(
            div()
                .text_sm()
                .child(format!("第 {page} 页 · 共 {total} 条")),
        )
        .child(
            Button::new(format!("{id_prefix}-next"))
                .small()
                .label("下一页")
                .disabled(!has_next)
                .on_click(on_next),
        )
}
