//! Hyperliquid 风格深色终端主题。
//!
//! 通过 `gpui-kit` 的全局主题 token 统一应用背景、面板、边框、主色与涨跌色，
//! 使市场、账户、策略管理页面及弹窗/表格/输入框保持一致。

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

/// 深色终端背景色（Hyperliquid 风格的墨绿黑）。
pub(crate) const HYPERLIQUID_BG: u32 = 0x0A1416;
/// 面板/卡片背景色。
pub(crate) const HYPERLIQUID_PANEL: u32 = 0x102023;
/// 主色（薄荷绿）。
pub(crate) const HYPERLIQUID_PRIMARY: u32 = 0x4FE3C1;
/// 上涨/买盘色。
pub(crate) const HYPERLIQUID_BULLISH: u32 = 0x2EBD85;
/// 下跌/卖盘色。
pub(crate) const HYPERLIQUID_BEARISH: u32 = 0xF45B5B;

/// 应用 Hyperliquid 风格深色主题。
pub(crate) fn apply_dark_theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.radius = px(4.);
        theme.radius_lg = px(6.);

        let background: Hsla = rgb(HYPERLIQUID_BG).into();
        let panel: Hsla = rgb(HYPERLIQUID_PANEL).into();
        let primary: Hsla = rgb(HYPERLIQUID_PRIMARY).into();
        let bullish: Hsla = rgb(HYPERLIQUID_BULLISH).into();
        let bearish: Hsla = rgb(HYPERLIQUID_BEARISH).into();
        let foreground: Hsla = rgb(0xE6F0EF).into();
        let muted_foreground: Hsla = rgb(0x8AA3A3).into();
        let border: Hsla = rgb(0x1C2D30).into();
        let danger: Hsla = rgb(0xE5484D).into();
        let success: Hsla = rgb(0x2EBD85).into();
        let warning: Hsla = rgb(0xE8B44C).into();

        let colors = &mut theme.colors;
        colors.background = background;
        colors.foreground = foreground;
        colors.border = border;
        colors.muted = panel;
        colors.muted_foreground = muted_foreground;
        colors.primary = primary;
        colors.primary_hover = rgb(0x6DEFD2).into();
        colors.primary_active = rgb(0x36C9AA).into();
        colors.primary_foreground = rgb(0x051310).into();
        colors.secondary = panel;
        colors.secondary_hover = rgb(0x173033).into();
        colors.secondary_active = rgb(0x1F3F43).into();
        colors.secondary_foreground = foreground;
        colors.accent = rgb(0x16302F).into();
        colors.accent_foreground = rgb(0x9FF5E3).into();
        colors.selection = rgb(0x244E4A).into();
        colors.ring = primary.opacity(0.55);

        colors.danger = danger;
        colors.danger_hover = rgb(0xF05A5F).into();
        colors.danger_active = rgb(0xC93D42).into();
        colors.danger_foreground = rgb(0xFF7B7B).into();
        colors.success = success;
        colors.success_hover = rgb(0x3ACF96).into();
        colors.success_active = rgb(0x259E70).into();
        colors.success_foreground = rgb(0x7AF0C4).into();
        colors.warning = warning;
        colors.warning_hover = rgb(0xF0C563).into();
        colors.warning_active = rgb(0xC99A3F).into();
        colors.warning_foreground = rgb(0xF6D58F).into();
        colors.info = primary;
        colors.info_hover = rgb(0x6DEFD2).into();
        colors.info_active = rgb(0x36C9AA).into();
        colors.info_foreground = rgb(0x9FF5E3).into();

        colors.chart_bullish = bullish;
        colors.chart_bearish = bearish;
        colors.chart_grid = rgb(0x1E3336).into();
        colors.chart_1 = primary;
        colors.chart_2 = bullish;
        colors.chart_3 = bearish;
        colors.chart_4 = rgb(0xF0B90B).into();
        colors.chart_5 = rgb(0xB15DFF).into();

        colors.button = panel;
        colors.button_hover = rgb(0x173033).into();
        colors.button_active = rgb(0x1F3F43).into();
        colors.button_foreground = foreground;
        colors.button_primary = primary;
        colors.button_primary_hover = rgb(0x6DEFD2).into();
        colors.button_primary_active = rgb(0x36C9AA).into();
        colors.button_primary_foreground = rgb(0x051310).into();
        colors.button_secondary = panel;
        colors.button_secondary_hover = rgb(0x173033).into();
        colors.button_secondary_active = rgb(0x1F3F43).into();
        colors.button_secondary_foreground = foreground;
        colors.button_danger = danger;
        colors.button_danger_hover = rgb(0xF05A5F).into();
        colors.button_danger_active = rgb(0xC93D42).into();
        colors.button_danger_foreground = rgb(0xFFFFFF).into();
        colors.button_info = primary.opacity(0.2);
        colors.button_info_hover = primary.opacity(0.28);
        colors.button_info_active = primary.opacity(0.34);
        colors.button_info_foreground = primary;
        colors.button_success = success;
        colors.button_success_hover = rgb(0x3ACF96).into();
        colors.button_success_active = rgb(0x259E70).into();
        colors.button_success_foreground = rgb(0x051310).into();
        colors.button_warning = warning;
        colors.button_warning_hover = rgb(0xF0C563).into();
        colors.button_warning_active = rgb(0xC99A3F).into();
        colors.button_warning_foreground = rgb(0x1A1405).into();

        colors.sidebar = rgb(0x091113).into();
        colors.sidebar_foreground = muted_foreground;
        colors.sidebar_border = border;
        colors.sidebar_accent = rgb(0x16302F).into();
        colors.sidebar_accent_foreground = primary;
        colors.sidebar_primary = primary;
        colors.sidebar_primary_foreground = rgb(0x051310).into();
        colors.title_bar = rgb(0x091113).into();
        colors.title_bar_border = border;
        colors.status_bar = rgb(0x091113).into();
        colors.status_bar_border = border;
        colors.window_border = border;

        colors.input = rgb(0x1F3538).into();
        colors.caret = primary;
        colors.popover = panel;
        colors.popover_foreground = foreground;
        colors.group_box = panel;
        colors.group_box_foreground = foreground;
        colors.skeleton = rgb(0x15292C).into();
        colors.switch = rgb(0x1F3538).into();
        colors.switch_thumb = foreground;
        colors.progress_bar = primary;
        colors.drag_border = primary;
        colors.drop_target = rgb(0x16302F).into();

        colors.table = rgb(0x0C1719).into();
        colors.table_even = rgb(0x0F1C1E).into();
        colors.table_head = rgb(0x102224).into();
        colors.table_head_foreground = muted_foreground;
        colors.table_hover = rgb(0x173033).into();
        colors.table_active = rgb(0x1B393C).into();
        colors.table_active_border = primary.opacity(0.5);
        colors.table_row_border = border;
        colors.table_foot = rgb(0x0C1719).into();
        colors.table_foot_foreground = muted_foreground;
        colors.list = rgb(0x0C1719).into();
        colors.list_even = rgb(0x0F1C1E).into();
        colors.list_head = rgb(0x102224).into();
        colors.list_hover = rgb(0x173033).into();
        colors.list_active = rgb(0x1B393C).into();
        colors.list_active_border = primary.opacity(0.5);
        colors.list_highlight_foreground = primary;

        colors.tab = panel;
        colors.tab_active = rgb(0x16302F).into();
        colors.tab_active_foreground = primary;
        colors.tab_bar = rgb(0x0C1719).into();
        colors.tab_bar_segmented = panel;
        colors.tab_foreground = muted_foreground;

        colors.scrollbar = background;
        colors.scrollbar_thumb = rgb(0x233E42).into();
        colors.scrollbar_thumb_hover = rgb(0x2E5256).into();
    });
}
