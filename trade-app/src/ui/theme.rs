//! Hyperliquid 风格深色 / 浅色终端主题。
//!
//! 通过 `gpui-kit` 的全局主题 token 统一应用背景、面板、边框、主色与涨跌色，
//! 使市场、账户、策略管理页面及弹窗/表格/输入框保持一致。
//!
//! 深色与浅色主题共用同一组语义 token（[`ThemePalette`]），界面代码只引用
//! `theme.colors.*`，不再写死颜色；`ui_snapshot` 会对两套主题做对比度与
//! token 完整性检查。

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

/// 界面字号阶梯（逻辑像素）：最小可读字号 12px（与 `.text_xs()` 的 0.75rem 一致）。
///
/// 文字元素通过 Tailwind 风格类名取字号（`text_xs` 12px → `text_sm` 14px →
/// `text_base` 16px → `text_lg` 18px → `text_xl`/`text_2xl` 用于指标数字），
/// 画布绘制文本统一使用 `FONT_MIN`；源码不得出现小于 12px 的字号声明
/// （单测 `no_font_size_below_minimum_in_app_sources` 守护）。
pub(crate) const FONT_MIN: f32 = 12.0;
/// 正文字号（与 `.text_sm()` 的 0.875rem 一致）。
pub(crate) const FONT_SM: f32 = 14.0;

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

/// 语义化主题配色表：深色与浅色主题各一份，字段一一对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThemePalette {
    /// 主题模式。
    pub(crate) mode: ThemeMode,
    /// 主题名称（用于 manifest 与测试输出）。
    pub(crate) name: &'static str,
    pub(crate) background: u32,
    pub(crate) panel: u32,
    pub(crate) chrome: u32,
    pub(crate) border: u32,
    pub(crate) foreground: u32,
    pub(crate) muted_foreground: u32,
    pub(crate) primary: u32,
    pub(crate) primary_hover: u32,
    pub(crate) primary_active: u32,
    pub(crate) primary_foreground: u32,
    pub(crate) surface_hover: u32,
    pub(crate) surface_active: u32,
    pub(crate) accent: u32,
    pub(crate) accent_foreground: u32,
    pub(crate) selection: u32,
    pub(crate) danger: u32,
    pub(crate) danger_hover: u32,
    pub(crate) danger_active: u32,
    pub(crate) danger_foreground: u32,
    pub(crate) danger_on: u32,
    pub(crate) success: u32,
    pub(crate) success_hover: u32,
    pub(crate) success_active: u32,
    pub(crate) success_foreground: u32,
    pub(crate) success_on: u32,
    pub(crate) warning: u32,
    pub(crate) warning_hover: u32,
    pub(crate) warning_active: u32,
    pub(crate) warning_foreground: u32,
    pub(crate) warning_on: u32,
    pub(crate) bullish: u32,
    pub(crate) bearish: u32,
    pub(crate) chart_grid: u32,
    pub(crate) chart_4: u32,
    pub(crate) chart_5: u32,
    /// K 线极值标签上的文字颜色（叠在涨跌色块之上）。
    pub(crate) chart_tag_foreground: u32,
    /// 模态弹窗遮罩色（0xRRGGBBAA，深浅主题分别映射）。
    pub(crate) overlay: u32,
    /// MACD DIF 曲线颜色。
    pub(crate) macd_dif: u32,
    /// MACD DEA 曲线颜色。
    pub(crate) macd_dea: u32,
    /// RSI 曲线颜色。
    pub(crate) rsi: u32,
    /// 分时均价线颜色。
    pub(crate) intraday_average: u32,
    pub(crate) input: u32,
    pub(crate) table: u32,
    pub(crate) table_even: u32,
    pub(crate) table_head: u32,
    pub(crate) skeleton: u32,
    pub(crate) scrollbar_thumb: u32,
    pub(crate) scrollbar_thumb_hover: u32,
}

/// 深色主题（Hyperliquid 墨绿黑终端，沿用既有配色）。
pub(crate) const DARK: ThemePalette = ThemePalette {
    mode: ThemeMode::Dark,
    name: "dark",
    background: HYPERLIQUID_BG,
    panel: HYPERLIQUID_PANEL,
    chrome: 0x091113,
    border: 0x1C2D30,
    foreground: 0xE6F0EF,
    muted_foreground: 0x8AA3A3,
    primary: HYPERLIQUID_PRIMARY,
    primary_hover: 0x6DEFD2,
    primary_active: 0x36C9AA,
    primary_foreground: 0x051310,
    surface_hover: 0x173033,
    surface_active: 0x1F3F43,
    accent: 0x16302F,
    accent_foreground: 0x9FF5E3,
    selection: 0x244E4A,
    danger: 0xD0403F,
    danger_hover: 0xDC4E4D,
    danger_active: 0xB53231,
    danger_foreground: 0xFF7B7B,
    danger_on: 0xFFFFFF,
    success: 0x2EBD85,
    success_hover: 0x3ACF96,
    success_active: 0x259E70,
    success_foreground: 0x7AF0C4,
    success_on: 0x051310,
    warning: 0xE8B44C,
    warning_hover: 0xF0C563,
    warning_active: 0xC99A3F,
    warning_foreground: 0xF6D58F,
    warning_on: 0x1A1405,
    bullish: HYPERLIQUID_BULLISH,
    bearish: HYPERLIQUID_BEARISH,
    chart_grid: 0x1E3336,
    chart_4: 0xF0B90B,
    chart_5: 0xB15DFF,
    chart_tag_foreground: 0xFFFFFF,
    overlay: 0x00000066,
    macd_dif: 0xF0B90B,
    macd_dea: 0xB15DFF,
    rsi: 0x4FA8FF,
    intraday_average: 0xF0B90B,
    input: 0x1F3538,
    table: 0x0C1719,
    table_even: 0x0F1C1E,
    table_head: 0x102224,
    skeleton: 0x15292C,
    scrollbar_thumb: 0x233E42,
    scrollbar_thumb_hover: 0x2E5256,
};

/// 浅色主题（日间终端：白色面板 + 深墨绿前景，所有文本对比度满足 WCAG AA）。
pub(crate) const LIGHT: ThemePalette = ThemePalette {
    mode: ThemeMode::Light,
    name: "light",
    background: 0xF4F7F8,
    panel: 0xFFFFFF,
    chrome: 0xE9EFF0,
    border: 0xA9BABC,
    foreground: 0x0E1A1C,
    muted_foreground: 0x54666A,
    primary: 0x0A6F5E,
    primary_hover: 0x085E4F,
    primary_active: 0x064D41,
    primary_foreground: 0xFFFFFF,
    surface_hover: 0xE8EEEF,
    surface_active: 0xDDE6E7,
    accent: 0xDCF3EE,
    accent_foreground: 0x064D41,
    selection: 0xC9E7E0,
    danger: 0xC0272B,
    danger_hover: 0xA82125,
    danger_active: 0x8F1C1F,
    danger_foreground: 0xA32024,
    danger_on: 0xFFFFFF,
    success: 0x0E7A52,
    success_hover: 0x0C6745,
    success_active: 0x0A5438,
    success_foreground: 0x0B6B48,
    success_on: 0xFFFFFF,
    warning: 0x8A6100,
    warning_hover: 0x755200,
    warning_active: 0x604300,
    warning_foreground: 0x745200,
    warning_on: 0xFFFFFF,
    bullish: 0x0E7A52,
    bearish: 0xC0272B,
    chart_grid: 0xE1E8E9,
    chart_4: 0x9A6E00,
    chart_5: 0x5E3A94,
    chart_tag_foreground: 0xFFFFFF,
    overlay: 0x0E1A1C66,
    macd_dif: 0x8A6100,
    macd_dea: 0x5E3A94,
    rsi: 0x1F5FA8,
    intraday_average: 0x8A6100,
    input: 0x7F9194,
    table: 0xFFFFFF,
    table_even: 0xF7FAFA,
    table_head: 0xEDF3F4,
    skeleton: 0xE6EDEE,
    scrollbar_thumb: 0xC2CFD1,
    scrollbar_thumb_hover: 0xA8B8BA,
};

impl ThemePalette {
    /// 返回该主题需要满足 WCAG AA 对比度的文本/背景 token 对。
    ///
    /// 每项为 `(说明, 文本色, 背景色)`，阈值统一为正文 4.5:1。
    #[cfg(test)]
    pub(crate) fn contrast_pairs(&self) -> Vec<(&'static str, u32, u32)> {
        vec![
            ("foreground/background", self.foreground, self.background),
            ("foreground/panel", self.foreground, self.panel),
            ("foreground/table", self.foreground, self.table),
            (
                "muted_foreground/background",
                self.muted_foreground,
                self.background,
            ),
            ("muted_foreground/panel", self.muted_foreground, self.panel),
            (
                "muted_foreground/table_head",
                self.muted_foreground,
                self.table_head,
            ),
            ("primary/background", self.primary, self.background),
            ("primary/panel", self.primary, self.panel),
            (
                "primary_foreground/primary",
                self.primary_foreground,
                self.primary,
            ),
            (
                "accent_foreground/accent",
                self.accent_foreground,
                self.accent,
            ),
            (
                "danger_foreground/background",
                self.danger_foreground,
                self.background,
            ),
            (
                "danger_foreground/panel",
                self.danger_foreground,
                self.panel,
            ),
            (
                "danger_foreground/table",
                self.danger_foreground,
                self.table,
            ),
            ("danger_on/danger", self.danger_on, self.danger),
            ("success/background", self.success, self.background),
            (
                "success_foreground/panel",
                self.success_foreground,
                self.panel,
            ),
            ("success_on/success", self.success_on, self.success),
            ("warning/background", self.warning, self.background),
            (
                "warning_foreground/panel",
                self.warning_foreground,
                self.panel,
            ),
            ("warning_on/warning", self.warning_on, self.warning),
            ("bullish/background", self.bullish, self.background),
            ("bullish/panel", self.bullish, self.panel),
            ("bullish/table", self.bullish, self.table),
            ("bearish/background", self.bearish, self.background),
            ("bearish/panel", self.bearish, self.panel),
            ("bearish/table", self.bearish, self.table),
            (
                "foreground/surface_hover",
                self.foreground,
                self.surface_hover,
            ),
            (
                "sidebar_foreground/chrome",
                self.muted_foreground,
                self.chrome,
            ),
        ]
    }
}

thread_local! {
    /// 当前线程生效的主题模式，供无法访问 `App` 的绘制辅助函数读取配色。
    static CURRENT_MODE: std::cell::Cell<ThemeMode> = const { std::cell::Cell::new(ThemeMode::Dark) };
}

/// 返回当前生效的主题模式。
pub(crate) fn current_mode() -> ThemeMode {
    CURRENT_MODE.with(std::cell::Cell::get)
}

/// 返回当前生效的配色表。
pub(crate) fn current_palette() -> &'static ThemePalette {
    palette(current_mode())
}

/// 当前主题的模态弹窗遮罩色（含透明度）。
pub(crate) fn overlay() -> Hsla {
    rgba(current_palette().overlay).into()
}

/// 按主题模式返回配色表。
pub(crate) fn palette(mode: ThemeMode) -> &'static ThemePalette {
    match mode {
        ThemeMode::Light => &LIGHT,
        _ => &DARK,
    }
}

/// 应用指定主题模式的配色。
pub(crate) fn apply_theme(mode: ThemeMode, cx: &mut App) {
    let palette = palette(mode);
    CURRENT_MODE.with(|current| current.set(palette.mode));
    Theme::change(palette.mode, None, cx);
    Theme::update(cx, |theme| {
        theme.radius = px(4.);
        theme.radius_lg = px(6.);

        let c = *palette;
        let background: Hsla = rgb(c.background).into();
        let panel: Hsla = rgb(c.panel).into();
        let primary: Hsla = rgb(c.primary).into();
        let bullish: Hsla = rgb(c.bullish).into();
        let bearish: Hsla = rgb(c.bearish).into();
        let foreground: Hsla = rgb(c.foreground).into();
        let muted_foreground: Hsla = rgb(c.muted_foreground).into();
        let border: Hsla = rgb(c.border).into();
        let danger: Hsla = rgb(c.danger).into();
        let success: Hsla = rgb(c.success).into();
        let warning: Hsla = rgb(c.warning).into();
        let chrome: Hsla = rgb(c.chrome).into();
        let accent: Hsla = rgb(c.accent).into();
        let accent_foreground: Hsla = rgb(c.accent_foreground).into();
        let table: Hsla = rgb(c.table).into();
        let table_even: Hsla = rgb(c.table_even).into();
        let table_head: Hsla = rgb(c.table_head).into();
        let surface_hover: Hsla = rgb(c.surface_hover).into();
        let surface_active: Hsla = rgb(c.surface_active).into();
        let primary_foreground: Hsla = rgb(c.primary_foreground).into();

        let colors = &mut theme.colors;
        colors.background = background;
        colors.foreground = foreground;
        colors.border = border;
        colors.muted = panel;
        colors.muted_foreground = muted_foreground;
        colors.primary = primary;
        colors.primary_hover = rgb(c.primary_hover).into();
        colors.primary_active = rgb(c.primary_active).into();
        colors.primary_foreground = primary_foreground;
        colors.secondary = panel;
        colors.secondary_hover = surface_hover;
        colors.secondary_active = surface_active;
        colors.secondary_foreground = foreground;
        colors.accent = accent;
        colors.accent_foreground = accent_foreground;
        colors.selection = rgb(c.selection).into();
        colors.ring = primary.opacity(0.55);

        colors.danger = danger;
        colors.danger_hover = rgb(c.danger_hover).into();
        colors.danger_active = rgb(c.danger_active).into();
        colors.danger_foreground = rgb(c.danger_foreground).into();
        colors.success = success;
        colors.success_hover = rgb(c.success_hover).into();
        colors.success_active = rgb(c.success_active).into();
        colors.success_foreground = rgb(c.success_foreground).into();
        colors.warning = warning;
        colors.warning_hover = rgb(c.warning_hover).into();
        colors.warning_active = rgb(c.warning_active).into();
        colors.warning_foreground = rgb(c.warning_foreground).into();
        colors.info = primary;
        colors.info_hover = rgb(c.primary_hover).into();
        colors.info_active = rgb(c.primary_active).into();
        colors.info_foreground = accent_foreground;

        colors.chart_bullish = bullish;
        colors.chart_bearish = bearish;
        colors.chart_grid = rgb(c.chart_grid).into();
        colors.chart_1 = primary;
        colors.chart_2 = bullish;
        colors.chart_3 = bearish;
        colors.chart_4 = rgb(c.chart_4).into();
        colors.chart_5 = rgb(c.chart_5).into();

        colors.button = panel;
        colors.button_hover = surface_hover;
        colors.button_active = surface_active;
        colors.button_foreground = foreground;
        colors.button_primary = primary;
        colors.button_primary_hover = rgb(c.primary_hover).into();
        colors.button_primary_active = rgb(c.primary_active).into();
        colors.button_primary_foreground = primary_foreground;
        colors.button_secondary = panel;
        colors.button_secondary_hover = surface_hover;
        colors.button_secondary_active = surface_active;
        colors.button_secondary_foreground = foreground;
        colors.button_danger = danger;
        colors.button_danger_hover = rgb(c.danger_hover).into();
        colors.button_danger_active = rgb(c.danger_active).into();
        colors.button_danger_foreground = rgb(c.danger_on).into();
        colors.button_info = primary.opacity(0.2);
        colors.button_info_hover = primary.opacity(0.28);
        colors.button_info_active = primary.opacity(0.34);
        colors.button_info_foreground = primary;
        colors.button_success = success;
        colors.button_success_hover = rgb(c.success_hover).into();
        colors.button_success_active = rgb(c.success_active).into();
        colors.button_success_foreground = rgb(c.success_on).into();
        colors.button_warning = warning;
        colors.button_warning_hover = rgb(c.warning_hover).into();
        colors.button_warning_active = rgb(c.warning_active).into();
        colors.button_warning_foreground = rgb(c.warning_on).into();

        colors.sidebar = chrome;
        colors.sidebar_foreground = muted_foreground;
        colors.sidebar_border = border;
        colors.sidebar_accent = accent;
        colors.sidebar_accent_foreground = primary;
        colors.sidebar_primary = primary;
        colors.sidebar_primary_foreground = primary_foreground;
        colors.title_bar = chrome;
        colors.title_bar_border = border;
        colors.status_bar = chrome;
        colors.status_bar_border = border;
        colors.window_border = border;

        colors.input = rgb(c.input).into();
        colors.caret = primary;
        colors.popover = panel;
        colors.popover_foreground = foreground;
        colors.group_box = panel;
        colors.group_box_foreground = foreground;
        colors.skeleton = rgb(c.skeleton).into();
        colors.switch = rgb(c.input).into();
        colors.switch_thumb = foreground;
        colors.progress_bar = primary;
        colors.drag_border = primary;
        colors.drop_target = accent;

        colors.table = table;
        colors.table_even = table_even;
        colors.table_head = table_head;
        colors.table_head_foreground = muted_foreground;
        colors.table_hover = surface_hover;
        colors.table_active = surface_active;
        colors.table_active_border = primary.opacity(0.5);
        colors.table_row_border = border;
        colors.table_foot = table;
        colors.table_foot_foreground = muted_foreground;
        colors.list = table;
        colors.list_even = table_even;
        colors.list_head = table_head;
        colors.list_hover = surface_hover;
        colors.list_active = surface_active;
        colors.list_active_border = primary.opacity(0.5);
        colors.list_highlight_foreground = primary;

        colors.tab = panel;
        colors.tab_active = accent;
        colors.tab_active_foreground = primary;
        colors.tab_bar = table;
        colors.tab_bar_segmented = panel;
        colors.tab_foreground = muted_foreground;

        colors.scrollbar = background;
        colors.scrollbar_thumb = rgb(c.scrollbar_thumb).into();
        colors.scrollbar_thumb_hover = rgb(c.scrollbar_thumb_hover).into();
    });
}

/// 保留旧名作为深色主题快捷入口（测试与调用方兼容）。
#[cfg(test)]
pub(crate) fn apply_dark_theme(cx: &mut App) {
    apply_theme(ThemeMode::Dark, cx);
}
