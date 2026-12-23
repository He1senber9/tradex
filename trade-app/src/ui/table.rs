//! 表格与分页组合组件。
//!
//! 分页栏作为表格卡片的一部分渲染在表格底部，而不是页面级独立元素；没有表格的
//! 页面不会出现分页栏。

use gpui_kit::component::button::Button;
use gpui_kit::component::table::{DataTable, TableDelegate, TableState};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

/// 服务端分页表格共享的页码与总数状态。
///
/// 只描述当前页码和筛选后总数，不负责发起网络请求；各面板在加载成功后写回
/// 总数，并通过 [`PaginationState::prev_page`] / [`PaginationState::next_page`]
/// 统一判断翻页边界。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PaginationState {
    page: u32,
    total: i64,
}

impl Default for PaginationState {
    fn default() -> Self {
        Self::new()
    }
}

impl PaginationState {
    /// 创建位于第一页且总数为 0 的初始分页状态。
    pub(crate) const fn new() -> Self {
        Self { page: 1, total: 0 }
    }

    /// 当前页码，从 1 开始。
    pub(crate) const fn page(self) -> u32 {
        self.page
    }

    /// 当前筛选条件下的记录总数。
    pub(crate) const fn total(self) -> i64 {
        self.total
    }

    /// 更新当前页码。
    pub(crate) const fn set_page(&mut self, page: u32) {
        self.page = page;
    }

    /// 更新当前筛选条件下的记录总数。
    pub(crate) const fn set_total(&mut self, total: i64) {
        self.total = total;
    }

    /// 重置到第一页并清空总数，用于连接切换或切回面板时清空旧视图。
    pub(crate) const fn reset(&mut self) {
        self.page = 1;
        self.total = 0;
    }

    /// 是否存在上一页。
    pub(crate) const fn has_prev(self) -> bool {
        self.page > 1
    }

    /// 按给定页大小判断是否存在下一页。
    pub(crate) fn has_next(self, page_size: u32) -> bool {
        i64::from(self.page).saturating_mul(i64::from(page_size)) < self.total
    }

    /// 返回上一页页码；已在第一页时返回 `None`。
    pub(crate) fn prev_page(self) -> Option<u32> {
        self.has_prev().then(|| self.page - 1)
    }

    /// 按给定页大小返回下一页页码；已到末页时返回 `None`。
    pub(crate) fn next_page(self, page_size: u32) -> Option<u32> {
        self.has_next(page_size)
            .then(|| self.page.checked_add(1))
            .flatten()
    }
}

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
    let has_next = i64::from(page).saturating_mul(i64::from(page_size)) < total;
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

#[cfg(test)]
mod tests {
    use super::PaginationState;

    #[test]
    fn pagination_starts_at_first_page_without_neighbors() {
        let pagination = PaginationState::new();
        assert_eq!(pagination.page(), 1);
        assert_eq!(pagination.total(), 0);
        assert!(!pagination.has_prev());
        assert!(!pagination.has_next(10));
        assert_eq!(pagination.prev_page(), None);
        assert_eq!(pagination.next_page(10), None);
    }

    #[test]
    fn pagination_computes_prev_and_next_boundaries() {
        let mut pagination = PaginationState::new();
        pagination.set_total(25);

        // 中间页同时拥有上一页与下一页。
        pagination.set_page(2);
        assert_eq!(pagination.prev_page(), Some(1));
        assert_eq!(pagination.next_page(10), Some(3));

        // 末页没有下一页，即使总数为页大小整数倍。
        pagination.set_page(3);
        assert_eq!(pagination.prev_page(), Some(2));
        assert_eq!(pagination.next_page(10), None);

        // 总数刚好等于当前页末尾时同样没有下一页；多一条时才允许翻页。
        pagination.set_page(2);
        pagination.set_total(20);
        assert_eq!(pagination.next_page(10), None);
        pagination.set_total(21);
        assert_eq!(pagination.next_page(10), Some(3));
    }

    #[test]
    fn pagination_resets_to_initial_state() {
        let mut pagination = PaginationState::new();
        pagination.set_page(4);
        pagination.set_total(99);
        pagination.reset();
        assert_eq!(pagination.page(), 1);
        assert_eq!(pagination.total(), 0);
    }
}
