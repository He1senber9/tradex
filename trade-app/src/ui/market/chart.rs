//! 行情图表绘制、格式化、几何与时间轴布局。
//!
//! 该模块只负责把行情数据画成统一格式的图表，并提供可单元测试的纯函数；
//! 不涉及网络、市场类型和面板状态。

use chrono::{DateTime, Utc};
use gpui_kit::*;
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive as _, ToPrimitive as _};

use trade_contract::models::market::ExchangeKlineSeries;
use trade_domain::models::market::{ExchangeKline, KlineInterval};

use super::indicators::{MacdSeries, RsiSeries};

/// 单根 K 线的固定槽位宽度（像素）。
///
/// 窗口变宽时不放大蜡烛，而是显示更多历史 K 线。
pub(super) const CANDLE_SLOT_WIDTH: f32 = 8.0;
/// K 线图右侧预留的空白区域占图表宽度的比例（八分之一）。
pub(super) const KLINE_RIGHT_GUTTER_RATIO: f32 = 0.125;
/// 时间轴固定高度。
pub(super) const TIME_AXIS_HEIGHT: f32 = 18.0;
/// 成交量副图区固定高度（含标题行与画布）。
pub(super) const VOLUME_SECTION_HEIGHT: f32 = 54.0;
/// MACD 副图区固定高度（含标题行与画布）。
pub(super) const MACD_SECTION_HEIGHT: f32 = 78.0;
/// RSI 副图区固定高度（含标题行与画布）。
pub(super) const RSI_SECTION_HEIGHT: f32 = 78.0;
/// 副图标题行固定高度。
pub(super) const SECTION_TITLE_HEIGHT: f32 = 14.0;
/// 头部数据行固定高度。
pub(super) const DATA_ROW_HEIGHT: f32 = 18.0;
/// 状态提示预留槽位固定高度。
pub(super) const STATUS_SLOT_HEIGHT: f32 = 16.0;
/// 顶部标题/周期切换行固定高度。
pub(super) const HEADER_TOP_ROW_HEIGHT: f32 = 24.0;
/// 图表卡片头部总固定高度（标题行 + 数据行 + 状态槽位 + 间距）。
pub(super) const HEADER_HEIGHT: f32 =
    HEADER_TOP_ROW_HEIGHT + DATA_ROW_HEIGHT * 2.0 + STATUS_SLOT_HEIGHT + 8.0;
/// 图表卡片内边距（与渲染 `p(px(CHART_CARD_PADDING))` 保持一致）。
pub(super) const CHART_CARD_PADDING: f32 = 12.0;
/// 图表卡片边框宽度（与渲染 `border(px(CHART_CARD_BORDER))` 保持一致）。
pub(super) const CHART_CARD_BORDER: f32 = 1.0;
/// 图表卡片头部与主体之间的间距（与渲染 `gap(px(CHART_CARD_GAP))` 保持一致）。
pub(super) const CHART_CARD_GAP: f32 = 8.0;
/// 主图区域最小可用高度；不足时布局返回 `None`，避免副图溢出。
pub(super) const MIN_MAIN_CHART_HEIGHT: f32 = 40.0;
/// 受限主体高度下各副图的最小可绘制高度（标题行 + 画布）。
pub(super) const COMPACT_SECTION_MIN_HEIGHT: f32 = 36.0;
/// RSI 超买 / 超卖参考线。
pub(super) const RSI_OVERBOUGHT: f32 = 70.0;
pub(super) const RSI_OVERSOLD: f32 = 30.0;
/// 右侧价格轴极值标签高度。
const EXTREME_TAG_HEIGHT: f32 = 16.0;
/// 时间轴标签之间的最小间距。
const AXIS_LABEL_GAP: f32 = 6.0;

// ---------------------------------------------------------------------------
// 统一格式化
// ---------------------------------------------------------------------------

fn trim_fixed_text(text: &str) -> String {
    let mut normalized = String::new();
    if let Some((whole, fraction)) = text.split_once('.') {
        let fraction = fraction.trim_end_matches('0');
        normalized.push_str(whole);
        if !fraction.is_empty() {
            normalized.push('.');
            normalized.push_str(fraction);
        }
    } else {
        normalized.push_str(text);
    }
    if normalized.is_empty() || normalized == "-" || normalized == "-0" {
        "0".to_owned()
    } else {
        normalized
    }
}

/// 按最多 4 位小数格式化价格，去除末尾多余的 0，不使用科学计数法。
pub(super) fn format_price_decimal(value: Decimal) -> String {
    // `Decimal::MAX` 等满量程值无法再扩到 4 位 scale，直接精确格式化会在
    // rust_decimal 中容量溢出；对 Display 文本截取前 4 位小数即可保留既有口径。
    let text = value.to_string();
    let text = if let Some((whole, fraction)) = text.split_once('.') {
        let fraction = &fraction[..fraction.len().min(4)];
        if fraction.is_empty() {
            whole.to_owned()
        } else {
            format!("{whole}.{fraction}")
        }
    } else {
        text
    };
    trim_fixed_text(&text)
}

/// 按最多 4 位小数格式化价格；非有限值与负零统一回落为 `"0"`。
///
/// 先使用 `f32` 的最短可往返十进制表示再转为 `Decimal`，避免直接按
/// `{:.4}` 输出时把二进制近似噪声（例如 `44310.99` 被格式化为
/// `44310.9883`）暴露到界面。
#[cfg(test)]
pub(super) fn format_price_f32(value: f32) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0".to_owned();
    }
    if let Ok(decimal) = format!("{value}").parse::<Decimal>() {
        return format_price_decimal(decimal);
    }
    trim_fixed_text(&format!("{value:.4}"))
}

/// 成交量使用与价格相同的格式规则。
pub(super) fn format_volume_decimal(value: Decimal) -> String {
    format_price_decimal(value)
}

/// 成交量展示统一清洗：非法负成交量按 0 处理。
///
/// 头部、副图标题与柱体绘制共用该口径，避免同一根 K 线显示负值而柱图为 0。
pub(super) fn display_volume(value: Decimal) -> Decimal {
    value.max(Decimal::ZERO)
}

/// 格式化清洗后的成交量。
pub(super) fn format_display_volume(value: Decimal) -> String {
    format_volume_decimal(display_volume(value))
}

/// 把成交量转换为有限非负的 f32，供柱体绘制与均价计算使用。
pub(super) fn kline_volume(value: Decimal) -> f32 {
    kline_price(display_volume(value))
}

/// 涨跌幅统一带正负号并保留 2 位小数，例如 `+1.23%` / `-0.50%`。
#[cfg(test)]
pub(super) fn format_change_percent(value: f32) -> String {
    let value = if value.is_finite() && value != 0.0 {
        value
    } else {
        0.0
    };
    format!("{value:+.2}%")
}

/// `f64` 路径的涨跌幅格式，用于 Decimal 中间运算溢出时的数值降级。
fn format_change_percent_f64(value: f64) -> String {
    let value = if value.is_finite() && value != 0.0 {
        value
    } else {
        0.0
    };
    format!("{value:+.2}%")
}

/// 计算相对基线的涨跌幅。
///
/// 优先使用 Decimal 的精确除法与乘法；仅在 Decimal 中间结果溢出时切换到
/// `f64`，保留真实方向与量级，而不是静默回落为 `+0.00%`。
fn decimal_change_percent(close: Decimal, baseline: Decimal) -> f64 {
    if baseline <= Decimal::ZERO {
        return 0.0;
    }
    if let Some(value) = close
        .checked_sub(baseline)
        .and_then(|change| change.checked_div(baseline))
        .and_then(|ratio| ratio.checked_mul(Decimal::from(100)))
        .and_then(|value| value.to_f32())
        .filter(|value| value.is_finite())
    {
        return f64::from(value);
    }

    let Some(close) = close.to_f64() else {
        return 0.0;
    };
    let Some(baseline) = baseline.to_f64() else {
        return 0.0;
    };
    if baseline <= 0.0 {
        return 0.0;
    }
    let value = (close - baseline) / baseline * 100.0;
    if value.is_finite() { value } else { 0.0 }
}

/// 极值标记文案统一为 `高 <价格>` / `低 <价格>`。
pub(super) fn format_extreme_label(is_high: bool, price: &str) -> String {
    let prefix = if is_high { "高" } else { "低" };
    format!("{prefix} {}", normalize_price_precision(price))
}

/// 价格标签统一至少保留两位小数（如 `439.9` → `439.90`），与主价格精度一致。
fn normalize_price_precision(price: &str) -> String {
    match price.split_once('.') {
        Some((_whole, fraction)) if fraction.len() >= 2 => price.to_owned(),
        Some((whole, fraction)) => format!("{whole}.{fraction}0"),
        None => format!("{price}.00"),
    }
}

/// MACD 指标数值统一保留 4 位小数，非有限值回落为 `0.0000`。
pub(super) fn format_macd_value(value: f32) -> String {
    let value = if value.is_finite() && value != 0.0 {
        value
    } else {
        0.0
    };
    format!("{value:.4}")
}

/// RSI 指标数值统一保留 2 位小数，非有限值回落为 `50.00`。
pub(super) fn format_rsi_value(value: f32) -> String {
    if !value.is_finite() {
        "50.00".to_owned()
    } else {
        format!("{value:.2}")
    }
}

/// 按周期格式化 UTC 时间标签。
///
/// 分时与分钟周期（1 分钟、5 分钟、15 分钟）为 `HH:MM`，
/// 小时周期（1 小时、4 小时）为 `MM-DD HH:MM`，日线为 `MM-DD`。
pub(super) fn chart_time_label(interval: KlineInterval, time: DateTime<Utc>) -> String {
    match interval {
        KlineInterval::OneMinute | KlineInterval::FiveMinutes | KlineInterval::FifteenMinutes => {
            time.format("%H:%M").to_string()
        }
        KlineInterval::OneHour | KlineInterval::FourHours => time.format("%m-%d %H:%M").to_string(),
        KlineInterval::OneDay => time.format("%m-%d").to_string(),
    }
}

pub(super) fn kline_price(value: Decimal) -> f32 {
    value
        .to_f32()
        .filter(|value| value.is_finite())
        .unwrap_or_default()
}

/// 价格区间最小正范围兜底，非法边界回落为最小范围。
pub(super) fn price_range(min_price: f32, max_price: f32) -> f32 {
    if !min_price.is_finite() || !max_price.is_finite() {
        return 1e-6;
    }
    (max_price - min_price).max(1e-6)
}

// ---------------------------------------------------------------------------
// 几何、布局与映射
// ---------------------------------------------------------------------------

/// 返回扣除右侧留白后的实际绘图区宽度；非法宽度返回 `None`。
pub(super) fn chart_plot_width(width: f32) -> Option<f32> {
    if !width.is_finite() || width <= 0.0 {
        return None;
    }
    let plot_width = (width * (1.0 - KLINE_RIGHT_GUTTER_RATIO)).max(CANDLE_SLOT_WIDTH);
    Some(plot_width.min(width))
}

/// 根据可用宽度和总数据量计算当前可见的 K 线根数。
///
/// 宽度不足以容纳一根完整蜡烛槽位时返回 0，避免槽位越过绘图区与右侧留白。
pub(super) fn visible_kline_count(plot_width: f32, total: usize) -> usize {
    if total == 0 || !plot_width.is_finite() || plot_width <= 0.0 {
        return 0;
    }
    let fit = (plot_width / CANDLE_SLOT_WIDTH).floor() as usize;
    if fit == 0 {
        return 0;
    }
    fit.min(total)
}

/// 四视图共用的布局高度：副图/时间轴固定，主图吸收剩余主体高度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ChartLayout {
    pub(super) main_height: f32,
    pub(super) time_axis_height: f32,
    pub(super) volume_section_height: f32,
    pub(super) macd_section_height: f32,
    pub(super) rsi_section_height: f32,
}

/// 根据工作区高度推导图表卡片主体可用高度。
#[cfg(test)]
pub(super) fn chart_body_height(workspace_height: f32) -> Option<f32> {
    if !workspace_height.is_finite() || workspace_height <= 0.0 {
        return None;
    }
    let chrome =
        CHART_CARD_PADDING * 2.0 + CHART_CARD_BORDER * 2.0 + CHART_CARD_GAP + HEADER_HEIGHT;
    let body_height = workspace_height - chrome;
    if !body_height.is_finite() || body_height <= 0.0 {
        return None;
    }
    Some(body_height)
}

/// 根据图表主体可用高度计算四视图共用布局；主体过矮时返回 `None`。
#[cfg(test)]
pub(super) fn chart_layout(body_height: f32) -> Option<ChartLayout> {
    chart_layout_with_indicators(body_height, true)
}

/// 按指标开关计算布局：关闭时隐藏 MACD/RSI 副图，主图吸收剩余高度。
pub(super) fn chart_layout_with_indicators(
    body_height: f32,
    show_indicators: bool,
) -> Option<ChartLayout> {
    if !body_height.is_finite() || body_height <= 0.0 {
        return None;
    }
    if !show_indicators {
        let fixed = TIME_AXIS_HEIGHT + VOLUME_SECTION_HEIGHT;
        let main_height = body_height - fixed;
        if !main_height.is_finite() || main_height < MIN_MAIN_CHART_HEIGHT {
            return None;
        }
        return Some(ChartLayout {
            main_height,
            time_axis_height: TIME_AXIS_HEIGHT,
            volume_section_height: VOLUME_SECTION_HEIGHT,
            macd_section_height: 0.0,
            rsi_section_height: 0.0,
        });
    }

    let fixed = TIME_AXIS_HEIGHT + VOLUME_SECTION_HEIGHT + MACD_SECTION_HEIGHT + RSI_SECTION_HEIGHT;
    if body_height >= fixed + MIN_MAIN_CHART_HEIGHT {
        return Some(ChartLayout {
            main_height: body_height - fixed,
            time_axis_height: TIME_AXIS_HEIGHT,
            volume_section_height: VOLUME_SECTION_HEIGHT,
            macd_section_height: MACD_SECTION_HEIGHT,
            rsi_section_height: RSI_SECTION_HEIGHT,
        });
    }

    // 受限主体高度：主图与时间轴保持最小值，剩余空间在三个副图之间线性分配，
    // 每个副图不低于 COMPACT_SECTION_MIN_HEIGHT，且总和严格等于主体高度。
    let remaining_sections = body_height - MIN_MAIN_CHART_HEIGHT - TIME_AXIS_HEIGHT;
    let min_sections = COMPACT_SECTION_MIN_HEIGHT * 3.0;
    if !remaining_sections.is_finite() || remaining_sections < min_sections {
        return None;
    }
    let nominal_sections = VOLUME_SECTION_HEIGHT + MACD_SECTION_HEIGHT + RSI_SECTION_HEIGHT;
    let progress =
        ((remaining_sections - min_sections) / (nominal_sections - min_sections)).clamp(0.0, 1.0);
    let volume_section_height = COMPACT_SECTION_MIN_HEIGHT
        + (VOLUME_SECTION_HEIGHT - COMPACT_SECTION_MIN_HEIGHT) * progress;
    let macd_section_height =
        COMPACT_SECTION_MIN_HEIGHT + (MACD_SECTION_HEIGHT - COMPACT_SECTION_MIN_HEIGHT) * progress;
    let rsi_section_height =
        COMPACT_SECTION_MIN_HEIGHT + (RSI_SECTION_HEIGHT - COMPACT_SECTION_MIN_HEIGHT) * progress;
    Some(ChartLayout {
        main_height: MIN_MAIN_CHART_HEIGHT,
        time_axis_height: TIME_AXIS_HEIGHT,
        volume_section_height,
        macd_section_height,
        rsi_section_height,
    })
}

/// 图表横轴映射方式：K 线固定槽位，分时等宽。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChartMappingMode {
    Slot,
    Even,
}

/// 绘制与悬停共用的 x 坐标映射。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ChartMapping {
    Slot {
        start_left: f32,
        slot_width: f32,
        visible_start: usize,
        visible_count: usize,
    },
    Even {
        left: f32,
        plot_width: f32,
        total: usize,
    },
}

impl ChartMapping {
    /// 返回图表数据索引对应的 x 坐标；不在绘制范围内返回 `None`。
    pub(super) fn x_of(&self, index: usize) -> Option<f32> {
        match *self {
            Self::Slot {
                start_left,
                slot_width,
                visible_start,
                visible_count,
            } => {
                if index < visible_start || index >= visible_start + visible_count {
                    return None;
                }
                Some(start_left + ((index - visible_start) as f32 + 0.5) * slot_width)
            }
            Self::Even {
                left,
                plot_width,
                total,
            } => {
                if total == 0 || index >= total {
                    return None;
                }
                if total == 1 {
                    Some(left + plot_width / 2.0)
                } else {
                    Some(left + index as f32 / (total - 1) as f32 * plot_width)
                }
            }
        }
    }

    /// 当前映射实际参与绘制的数据索引区间 `[start, end)`。
    pub(super) fn visible_range(&self, total: usize) -> (usize, usize) {
        match *self {
            Self::Slot {
                visible_start,
                visible_count,
                ..
            } => (visible_start, (visible_start + visible_count).min(total)),
            Self::Even { .. } => (0, total),
        }
    }

    /// 把窗口横坐标映射为数据索引；留白、左侧空区、图表外与越界均返回 `None`。
    pub(super) fn hover_index(&self, window_x: f32) -> Option<usize> {
        if !window_x.is_finite() {
            return None;
        }
        match *self {
            Self::Slot {
                start_left,
                slot_width,
                visible_start,
                visible_count,
            } => {
                if slot_width <= 0.0 || visible_count == 0 {
                    return None;
                }
                let total_width = visible_count as f32 * slot_width;
                let relative = window_x - start_left;
                if relative < 0.0 || relative >= total_width {
                    return None;
                }
                let offset = (relative / slot_width).floor() as usize;
                Some(visible_start + offset.min(visible_count - 1))
            }
            Self::Even {
                left,
                plot_width,
                total,
            } => {
                if plot_width <= 0.0 || total == 0 {
                    return None;
                }
                let relative = window_x - left;
                if relative < 0.0 || relative >= plot_width {
                    return None;
                }
                if total == 1 {
                    return Some(0);
                }
                let index = relative / plot_width * (total - 1) as f32;
                Some((index.round() as usize).min(total - 1))
            }
        }
    }
}

/// 画布布局信息，供鼠标悬停时把窗口坐标换算为数据索引。
#[derive(Clone, Copy, Default)]
pub(super) struct CandlePlot {
    left: f32,
    width: f32,
}

impl CandlePlot {
    pub(super) fn from_bounds(bounds: &Bounds<Pixels>) -> Self {
        Self {
            left: bounds.origin.x.as_f32(),
            width: bounds.size.width.as_f32(),
        }
    }

    #[cfg(test)]
    pub(super) fn from_parts(left: f32, width: f32) -> Self {
        Self { left, width }
    }

    #[cfg(test)]
    pub(super) fn is_unset(&self) -> bool {
        self.width <= 0.0
    }

    fn slot_mapping(&self, total: usize) -> Option<ChartMapping> {
        if total == 0 {
            return None;
        }
        let plot_width = chart_plot_width(self.width)?;
        let visible_count = visible_kline_count(plot_width, total);
        if visible_count == 0 {
            return None;
        }
        let total_width = visible_count as f32 * CANDLE_SLOT_WIDTH;
        let start_left = self.left + (plot_width - total_width).max(0.0);
        Some(ChartMapping::Slot {
            start_left,
            slot_width: CANDLE_SLOT_WIDTH,
            visible_start: total - visible_count,
            visible_count,
        })
    }

    fn even_mapping(&self, total: usize) -> Option<ChartMapping> {
        if total == 0 {
            return None;
        }
        let plot_width = chart_plot_width(self.width)?;
        Some(ChartMapping::Even {
            left: self.left,
            plot_width,
            total,
        })
    }

    fn mapping(&self, total: usize, mode: ChartMappingMode) -> Option<ChartMapping> {
        match mode {
            ChartMappingMode::Slot => self.slot_mapping(total),
            ChartMappingMode::Even => self.even_mapping(total),
        }
    }

    /// 返回窗口横坐标命中的 K 线索引；在蜡烛区域外返回 `None`。
    pub(super) fn hover_index(&self, window_x: f32, total: usize) -> Option<usize> {
        self.slot_mapping(total)?.hover_index(window_x)
    }

    /// 按等宽时间轴把窗口横坐标映射为分时图数据点索引；右侧留白不触发悬停。
    pub(super) fn hover_index_even(&self, window_x: f32, total: usize) -> Option<usize> {
        self.even_mapping(total)?.hover_index(window_x)
    }
}

fn mapping_for_bounds(
    bounds: &Bounds<Pixels>,
    total: usize,
    mode: ChartMappingMode,
) -> Option<ChartMapping> {
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    if !width.is_finite() || width <= 0.0 || !height.is_finite() || height <= 0.0 {
        return None;
    }
    CandlePlot::from_bounds(bounds).mapping(total, mode)
}

// ---------------------------------------------------------------------------
// 时间轴与网格
// ---------------------------------------------------------------------------

/// 根据周期和 K 线数量计算横轴标签步长，避免底部时间标签过密。
///
/// 分钟周期保留约 5 个标签，小时/日线周期标签较长，只保留约 4 个。
pub(super) fn kline_tick_margin(interval: KlineInterval, count: usize) -> usize {
    let target = match interval {
        KlineInterval::OneMinute | KlineInterval::FiveMinutes | KlineInterval::FifteenMinutes => 5,
        KlineInterval::OneHour | KlineInterval::FourHours | KlineInterval::OneDay => 4,
    };
    (count / target).max(1)
}

/// 时间轴/网格共用的刻度。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct AxisTick {
    pub(super) x: f32,
    pub(super) label: String,
}

/// 以画布实际边界计算的轴几何信息。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct AxisGeometry {
    pub(super) left: f32,
    pub(super) plot_width: f32,
    pub(super) ticks: Vec<AxisTick>,
}

impl AxisGeometry {
    pub(super) fn from_bounds(
        bounds: &Bounds<Pixels>,
        mapping: ChartMapping,
        items: &[ExchangeKline],
        interval: KlineInterval,
    ) -> Option<Self> {
        let left = bounds.origin.x.as_f32();
        let width = bounds.size.width.as_f32();
        let plot_width = chart_plot_width(width)?;
        let total = items.len();
        if total == 0 {
            return Some(Self {
                left,
                plot_width,
                ticks: Vec::new(),
            });
        }
        let (start, end) = mapping.visible_range(total);
        if start >= end {
            return Some(Self {
                left,
                plot_width,
                ticks: Vec::new(),
            });
        }
        let margin = kline_tick_margin(interval, end - start).max(1);
        let mut ticks = Vec::new();
        for (index, item) in items.iter().enumerate().take(end).skip(start) {
            if !(total - 1 - index).is_multiple_of(margin) {
                continue;
            }
            if let Some(x) = mapping.x_of(index) {
                ticks.push(AxisTick {
                    x,
                    label: chart_time_label(interval, item.open_time),
                });
            }
        }
        Some(Self {
            left,
            plot_width,
            ticks,
        })
    }
}

/// 经过边界裁剪与相邻避让后的时间轴标签。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct AxisLabel {
    /// 对应 `ticks` 中的下标，绘制时直接复用同下标已测量的文本。
    pub(super) tick_index: usize,
    pub(super) tick_x: f32,
    pub(super) text_x: f32,
    pub(super) text_width: f32,
    pub(super) label: String,
}

/// 在 `[left, right]` 内裁剪并跳过重叠的时间标签。
///
/// `measure` 接收刻度下标与文本，避免相同文本标签之间的歧义和重复查找。
pub(super) fn layout_axis_labels(
    left: f32,
    right: f32,
    ticks: &[AxisTick],
    measure: &impl Fn(usize, &str) -> f32,
) -> Vec<AxisLabel> {
    if !left.is_finite() || !right.is_finite() || right <= left {
        return Vec::new();
    }
    let available = right - left;
    let mut labels: Vec<AxisLabel> = Vec::new();
    let mut last_right = f32::NEG_INFINITY;
    for (index, tick) in ticks.iter().enumerate() {
        if !tick.x.is_finite() {
            continue;
        }
        let width = measure(index, &tick.label);
        if !width.is_finite() || width <= 0.0 || width > available {
            continue;
        }
        let text_x = (tick.x - width / 2.0).clamp(left, (right - width).max(left));
        if text_x < last_right + AXIS_LABEL_GAP {
            continue;
        }
        labels.push(AxisLabel {
            tick_index: index,
            tick_x: tick.x,
            text_x,
            text_width: width,
            label: tick.label.clone(),
        });
        last_right = text_x + width;
    }
    labels
}

fn paint_vertical_grid(
    ticks: &[AxisTick],
    top: f32,
    height: f32,
    color: Hsla,
    window: &mut Window,
) {
    if height <= 0.0 {
        return;
    }
    for tick in ticks {
        if !tick.x.is_finite() {
            continue;
        }
        window.paint_quad(fill(
            Bounds {
                origin: point(px(tick.x - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            color,
        ));
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HorizontalPaintKind {
    Grid,
    RsiReference,
}

#[cfg(test)]
pub(super) mod paint_probe {
    use std::cell::RefCell;

    use super::HorizontalPaintKind;

    thread_local! {
        static HORIZONTAL_WIDTHS: RefCell<Vec<(HorizontalPaintKind, f32)>> =
            const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn record(kind: HorizontalPaintKind, width: f32) {
        HORIZONTAL_WIDTHS.with_borrow_mut(|widths| widths.push((kind, width)));
    }

    pub(crate) fn reset() {
        HORIZONTAL_WIDTHS.with_borrow_mut(Vec::clear);
    }

    pub(crate) fn take() -> Vec<(HorizontalPaintKind, f32)> {
        HORIZONTAL_WIDTHS.with_borrow_mut(std::mem::take)
    }
}

/// 在绘图区绘制等距水平参考线（不包含上下边界）。
fn paint_horizontal_grid(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    divisions: usize,
    color: Hsla,
    window: &mut Window,
) {
    if divisions < 2 || width <= 0.0 || height <= 0.0 {
        return;
    }
    #[cfg(test)]
    paint_probe::record(HorizontalPaintKind::Grid, width);
    for index in 1..divisions {
        let y = top + height * index as f32 / divisions as f32;
        window.paint_quad(fill(
            Bounds {
                origin: point(px(left), px(y)),
                size: size(px(width), px(1.0)),
            },
            color,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_time_axis(
    bounds: &Bounds<Pixels>,
    items: &[ExchangeKline],
    interval: KlineInterval,
    mode: ChartMappingMode,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    if items.is_empty() || height <= 0.0 {
        return;
    }
    let Some(mapping) = mapping_for_bounds(bounds, items.len(), mode) else {
        return;
    };
    let Some(geometry) = AxisGeometry::from_bounds(bounds, mapping, items, interval) else {
        return;
    };
    let right = left + geometry.plot_width;
    let font_size = px(crate::ui::theme::FONT_MIN);
    let line_height = px(crate::ui::theme::FONT_SM);
    let text_y = top + ((height - crate::ui::theme::FONT_SM) / 2.0).max(0.0);
    let mut shaped = Vec::with_capacity(geometry.ticks.len());
    for tick in &geometry.ticks {
        let label: SharedString = tick.label.clone().into();
        let run = TextRun {
            len: label.len(),
            font: Font::default(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(label, font_size, &[run], None);
        let width = line.width().as_f32();
        shaped.push((width, line));
    }
    let labels = layout_axis_labels(left, right, &geometry.ticks, &|index, _| {
        shaped.get(index).map_or(0.0, |(width, _)| *width)
    });
    for label in labels {
        let Some((_, line)) = shaped.get(label.tick_index) else {
            continue;
        };
        let _ = line.paint(
            point(px(label.text_x), px(text_y)),
            line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

// ---------------------------------------------------------------------------
// 派生数据与头部模型
// ---------------------------------------------------------------------------

/// 分时图中的单个数据点。
///
/// `close`/`high`/`low`/`average` 供几何计算与绘制使用；对应的
/// `*_decimal` 字段保留原始 `Decimal` 精度，专供头部与极值标签格式化，
/// 避免 `Decimal -> f32` 转换造成显示精度丢失。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct IntradayPoint {
    /// 该分钟收盘价。
    pub(super) close: f32,
    /// 该分钟最高价。
    pub(super) high: f32,
    /// 该分钟最低价。
    pub(super) low: f32,
    /// 从区间起点累计的成交量加权均价。
    pub(super) average: f32,
    /// 该分钟成交量。
    pub(super) volume: f32,
    /// 该分钟收盘价（Decimal 显示精度）。
    pub(super) close_decimal: Decimal,
    /// 该分钟最高价（Decimal 显示精度）。
    pub(super) high_decimal: Decimal,
    /// 该分钟最低价（Decimal 显示精度）。
    pub(super) low_decimal: Decimal,
    /// 累计成交量加权均价（Decimal 显示精度）。
    pub(super) average_decimal: Decimal,
    /// 该分钟是否上涨（收盘 >= 开盘）。
    pub(super) bullish: bool,
}

/// 从分钟 K 线构造分时图数据：收盘价、累计均价线与成交量。
pub(super) fn build_intraday_points(items: &[ExchangeKline]) -> Vec<IntradayPoint> {
    let mut cumulative_turnover = 0.0_f64;
    let mut cumulative_volume = 0.0_f64;
    let mut cumulative_turnover_decimal = Decimal::ZERO;
    let mut cumulative_volume_decimal = Decimal::ZERO;
    items
        .iter()
        .map(|kline| {
            let close_decimal = kline.close.max(Decimal::ZERO);
            let high_decimal = kline.high.max(Decimal::ZERO);
            let low_decimal = kline.low.max(Decimal::ZERO);
            let volume_decimal = display_volume(kline.volume);
            let close = kline_price(close_decimal);
            let high = kline_price(high_decimal);
            let low = kline_price(low_decimal);
            let volume = kline_volume(kline.volume);
            cumulative_turnover += f64::from(close) * f64::from(volume);
            cumulative_volume += f64::from(volume);
            let average = if cumulative_volume > 0.0 && cumulative_volume.is_finite() {
                let value = (cumulative_turnover / cumulative_volume) as f32;
                if value.is_finite() { value } else { close }
            } else {
                close
            };
            let next_turnover = close_decimal
                .checked_mul(volume_decimal)
                .and_then(|value| cumulative_turnover_decimal.checked_add(value));
            let next_volume = cumulative_volume_decimal.checked_add(volume_decimal);
            let average_decimal =
                if let (Some(turnover), Some(total_volume)) = (next_turnover, next_volume) {
                    cumulative_turnover_decimal = turnover;
                    cumulative_volume_decimal = total_volume;
                    if cumulative_volume_decimal > Decimal::ZERO {
                        cumulative_turnover_decimal
                            .checked_div(cumulative_volume_decimal)
                            .unwrap_or(close_decimal)
                    } else {
                        close_decimal
                    }
                } else {
                    // Decimal 累计一旦溢出，就同步清空 Decimal 与 f64 路径，
                    // 并用当前曲线均价回填本条展示值，避免后续点继续基于旧累计。
                    cumulative_turnover_decimal = Decimal::ZERO;
                    cumulative_volume_decimal = Decimal::ZERO;
                    cumulative_turnover = 0.0;
                    cumulative_volume = 0.0;
                    Decimal::from_f32(average).unwrap_or(close_decimal)
                };
            IntradayPoint {
                close,
                high,
                low,
                average,
                volume,
                close_decimal,
                high_decimal,
                low_decimal,
                average_decimal,
                bullish: kline.close >= kline.open,
            }
        })
        .collect()
}

/// 四视图共享的派生数据：分时点、MACD 与 RSI。
#[derive(Debug, Clone, Default)]
pub(super) struct ChartDerivedData {
    pub(super) intraday: Vec<IntradayPoint>,
    pub(super) macd: MacdSeries,
    pub(super) rsi: RsiSeries,
}

impl ChartDerivedData {
    #[cfg(test)]
    pub(super) fn from_items(items: &[ExchangeKline]) -> Self {
        Self::from_items_for_view(items, true)
    }

    /// 按视图构造派生数据；K 线视图跳过无用的分时累计均价计算。
    pub(super) fn from_items_for_view(items: &[ExchangeKline], is_intraday: bool) -> Self {
        Self {
            intraday: if is_intraday {
                build_intraday_points(items)
            } else {
                Vec::new()
            },
            macd: MacdSeries::from_klines(items),
            rsi: RsiSeries::from_klines(items),
        }
    }
}

/// 当前选中索引对应的指标展示文案与柱体方向。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct IndicatorTexts {
    pub(super) dif: String,
    pub(super) dea: String,
    pub(super) macd: String,
    pub(super) histogram: f32,
    pub(super) rsi: String,
}

impl ChartDerivedData {
    pub(super) fn indicator_texts(&self, index: usize) -> IndicatorTexts {
        let (dif, dea, macd, histogram) = if index < self.macd.len() {
            let histogram = if self.macd.histogram[index].is_finite() {
                self.macd.histogram[index]
            } else {
                0.0
            };
            (
                format_macd_value(self.macd.dif[index]),
                format_macd_value(self.macd.dea[index]),
                format_macd_value(histogram),
                histogram,
            )
        } else {
            (
                format_macd_value(0.0),
                format_macd_value(0.0),
                format_macd_value(0.0),
                0.0,
            )
        };
        let rsi = if index < self.rsi.len() {
            format_rsi_value(self.rsi.values[index])
        } else {
            format_rsi_value(f32::NAN)
        };
        IndicatorTexts {
            dif,
            dea,
            macd,
            histogram,
            rsi,
        }
    }
}

/// 头部数据字段颜色语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HeaderTone {
    Default,
    Bullish,
    Bearish,
}

/// 头部数据行中的单个字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HeaderField {
    pub(super) label: &'static str,
    pub(super) value: String,
    pub(super) tone: HeaderTone,
}

/// 头部数据行纯展示模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChartHeaderModel {
    pub(super) time_label: String,
    pub(super) fields: Vec<HeaderField>,
}

impl ChartHeaderModel {
    /// 根据视图类型、周期、数据与悬停索引生成头部字段。
    ///
    /// 悬停索引越界或未悬停时回落为最新一根。
    #[cfg(test)]
    pub(super) fn from_items(
        is_intraday: bool,
        interval: KlineInterval,
        items: &[ExchangeKline],
        hover_index: Option<usize>,
    ) -> Option<Self> {
        let points = if is_intraday {
            build_intraday_points(items)
        } else {
            Vec::new()
        };
        Self::from_items_with_points(is_intraday, interval, items, &points, hover_index)
    }

    /// 使用已计算的分时点生成头部字段，避免分时视图重复构造累计均价。
    pub(super) fn from_items_with_points(
        is_intraday: bool,
        interval: KlineInterval,
        items: &[ExchangeKline],
        points: &[IntradayPoint],
        hover_index: Option<usize>,
    ) -> Option<Self> {
        if items.is_empty() {
            return None;
        }
        let selected = hover_index
            .filter(|index| *index < items.len())
            .unwrap_or(items.len() - 1);
        let kline = &items[selected];
        let time_label = chart_time_label(interval, kline.open_time);
        let fields = if is_intraday {
            let point = *points.get(selected)?;
            let baseline = items[0].open;
            let pct = decimal_change_percent(point.close_decimal, baseline);
            let tone = if pct >= 0.0 {
                HeaderTone::Bullish
            } else {
                HeaderTone::Bearish
            };
            vec![
                HeaderField {
                    label: "价",
                    value: format_price_decimal(point.close_decimal),
                    tone: HeaderTone::Default,
                },
                HeaderField {
                    label: "均",
                    value: format_price_decimal(point.average_decimal),
                    tone: HeaderTone::Default,
                },
                HeaderField {
                    label: "涨跌",
                    value: format_change_percent_f64(pct),
                    tone,
                },
                HeaderField {
                    label: "量",
                    value: format_display_volume(kline.volume),
                    tone: HeaderTone::Default,
                },
            ]
        } else {
            vec![
                HeaderField {
                    label: "开",
                    value: format_price_decimal(kline.open),
                    tone: HeaderTone::Default,
                },
                HeaderField {
                    label: "高",
                    value: format_price_decimal(kline.high),
                    tone: HeaderTone::Default,
                },
                HeaderField {
                    label: "低",
                    value: format_price_decimal(kline.low),
                    tone: HeaderTone::Default,
                },
                HeaderField {
                    label: "收",
                    value: format_price_decimal(kline.close),
                    tone: HeaderTone::Default,
                },
                HeaderField {
                    label: "量",
                    value: format_display_volume(kline.volume),
                    tone: HeaderTone::Default,
                },
            ]
        };
        Some(Self { time_label, fields })
    }
}

/// 图表主体数据状态分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChartDataState {
    Loading,
    /// 尚无成功数据时的失败状态；错误文案由页眉通知条统一展示。
    Failed,
    Empty,
    /// 已有可用序列，包含刷新失败但保留旧数据的情况。
    Ready,
}

pub(super) fn chart_data_state(
    series: Option<&ExchangeKlineSeries>,
    error: Option<&str>,
) -> ChartDataState {
    match (series, error) {
        (Some(series), _) if series.items.is_empty() => ChartDataState::Empty,
        (Some(_), _) => ChartDataState::Ready,
        (None, Some(_)) => ChartDataState::Failed,
        (None, None) => ChartDataState::Loading,
    }
}

// ---------------------------------------------------------------------------
// 绘制
// ---------------------------------------------------------------------------

/// K 线与指标绘制使用的主题颜色。
#[derive(Clone, Copy)]
pub(super) struct CandlePalette {
    pub(super) bullish: Hsla,
    pub(super) bearish: Hsla,
    pub(super) grid: Hsla,
    pub(super) crosshair: Hsla,
    /// 价格轴刻度文字颜色。
    pub(super) axis: Hsla,
    pub(super) dif: Hsla,
    pub(super) dea: Hsla,
    pub(super) rsi: Hsla,
}

/// 绘制紧邻排列的 K 线（蜡烛）与网格。
///
/// 主流行情软件的 K 线实体之间几乎没有空隙，因此这里自行绘制矩形，而不是
/// 使用组件库固定 40% 内边距的蜡烛图。
pub(super) fn paint_candles(
    bounds: &Bounds<Pixels>,
    items: &[ExchangeKline],
    interval: KlineInterval,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) {
    let total = items.len();
    let Some(mapping) = mapping_for_bounds(bounds, total, ChartMappingMode::Slot) else {
        return;
    };
    let Some(geometry) = AxisGeometry::from_bounds(bounds, mapping, items, interval) else {
        return;
    };
    let (start, end) = mapping.visible_range(total);
    if start >= end {
        return;
    }
    let visible = &items[start..end];
    let left = geometry.left;
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    let plot_width = geometry.plot_width;

    let (min_price, max_price) = visible
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), kline| {
            (
                lo.min(kline_price(kline.low)),
                hi.max(kline_price(kline.high)),
            )
        });
    if !min_price.is_finite() || !max_price.is_finite() {
        return;
    }
    let range = price_range(min_price, max_price);
    let pad = height * 0.06;
    let plot_height = (height - pad * 2.0).max(1.0);
    let y_of = |price: f32| top + pad + (max_price - price) / range * plot_height;

    // 背景网格先行绘制，避免遮挡蜡烛。
    paint_horizontal_grid(left, top, plot_width, height, 4, palette.grid, window);
    paint_vertical_grid(&geometry.ticks, top, height, palette.grid, window);

    let slot = CANDLE_SLOT_WIDTH;
    let gap = (slot * 0.1).min(1.0);
    let body_width = (slot - gap).max(1.0);

    for (offset, kline) in items[start..end].iter().enumerate() {
        let index = start + offset;
        let Some(center) = mapping.x_of(index) else {
            continue;
        };
        let open = y_of(kline_price(kline.open));
        let high = y_of(kline_price(kline.high));
        let low = y_of(kline_price(kline.low));
        let close = y_of(kline_price(kline.close));
        let bullish_candle = kline.close >= kline.open;
        let color = if bullish_candle {
            palette.bullish
        } else {
            palette.bearish
        };

        let wick_top = high.min(low);
        let wick_bottom = high.max(low);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(center - 0.5), px(wick_top)),
                size: size(px(1.0), px((wick_bottom - wick_top).max(1.0))),
            },
            color,
        ));

        let (body_top, body_bottom) = if bullish_candle {
            (close, open)
        } else {
            (open, close)
        };
        let body_bottom = body_bottom.max(body_top + 1.0);
        let body_left = center - slot / 2.0 + gap / 2.0;
        window.paint_quad(fill(
            Bounds {
                origin: point(px(body_left), px(body_top)),
                size: size(px(body_width), px(body_bottom - body_top)),
            },
            color,
        ));
    }

    // 标注可见区间内的最高价与最低价。
    let (high_index, low_index) = visible_extreme_indices(
        visible.iter().map(|kline| kline_price(kline.high)),
        visible.iter().map(|kline| kline_price(kline.low)),
    );
    let (high_y, low_y) = (
        high_index.map(|index| y_of(kline_price(visible[index].high))),
        low_index.map(|index| y_of(kline_price(visible[index].low))),
    );
    let (high_tag_y, low_tag_y) = tag_positions_for(bounds, high_y, low_y);
    if let Some(index) = high_index {
        let global = start + index;
        if let Some(x) = mapping.x_of(global) {
            let label = format_extreme_label(true, &format_price_decimal(items[global].high));
            paint_extreme_marker(
                bounds,
                plot_width,
                x,
                y_of(kline_price(items[global].high)),
                high_tag_y,
                true,
                label,
                palette.bullish,
                window,
                cx,
            );
        }
    }
    if let Some(index) = low_index {
        let global = start + index;
        if let Some(x) = mapping.x_of(global) {
            let label = format_extreme_label(false, &format_price_decimal(items[global].low));
            paint_extreme_marker(
                bounds,
                plot_width,
                x,
                y_of(kline_price(items[global].low)),
                low_tag_y,
                false,
                label,
                palette.bearish,
                window,
                cx,
            );
        }
    }

    let axis_skip: Vec<f32> =
        axis_skip_positions(high_index.map(|_| high_tag_y), low_index.map(|_| low_tag_y));
    paint_price_axis(
        bounds,
        plot_width,
        min_price,
        max_price,
        &y_of,
        &axis_skip,
        palette.axis,
        window,
        cx,
    );

    if let Some(index) = hover_index
        && let Some(center) = mapping.x_of(index)
    {
        let close_y = y_of(kline_price(items[index].close));
        window.paint_quad(fill(
            Bounds {
                origin: point(px(center - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            palette.crosshair,
        ));
        window.paint_quad(fill(
            Bounds {
                origin: point(px(left), px(close_y - 0.5)),
                size: size(px(plot_width), px(1.0)),
            },
            palette.crosshair,
        ));
    }
}

/// 绘制分时图：价格线、均价线与基准参考线。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_intraday(
    bounds: &Bounds<Pixels>,
    items: &[ExchangeKline],
    points: &[IntradayPoint],
    baseline: Option<f32>,
    interval: KlineInterval,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) {
    if items.is_empty() || points.is_empty() || items.len() != points.len() {
        return;
    }
    let Some(mapping) = mapping_for_bounds(bounds, items.len(), ChartMappingMode::Even) else {
        return;
    };
    let Some(geometry) = AxisGeometry::from_bounds(bounds, mapping, items, interval) else {
        return;
    };
    let left = geometry.left;
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    let plot_width = geometry.plot_width;

    let (mut min_price, mut max_price) =
        points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), point| {
            let close = if point.close.is_finite() {
                point.close
            } else {
                0.0
            };
            let average = if point.average.is_finite() {
                point.average
            } else {
                close
            };
            (lo.min(close).min(average), hi.max(close).max(average))
        });
    if !min_price.is_finite() || !max_price.is_finite() {
        return;
    }
    if let Some(baseline) = baseline
        && baseline.is_finite()
    {
        min_price = min_price.min(baseline);
        max_price = max_price.max(baseline);
    }
    let range = price_range(min_price, max_price);
    let pad = height * 0.06;
    let plot_height = (height - pad * 2.0).max(1.0);
    let y_of = |price: f32| top + pad + (max_price - price) / range * plot_height;
    let x_of = |index: usize| mapping.x_of(index).unwrap_or(left);

    paint_horizontal_grid(left, top, plot_width, height, 4, palette.grid, window);
    paint_vertical_grid(&geometry.ticks, top, height, palette.grid, window);
    if let Some(baseline) = baseline
        && baseline.is_finite()
    {
        let y = y_of(baseline);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(left), px(y - 0.5)),
                size: size(px(plot_width), px(1.0)),
            },
            palette.crosshair,
        ));
    }

    let rising =
        baseline.is_none_or(|baseline| points.last().is_some_and(|point| point.close >= baseline));
    let price_color = if rising {
        palette.bullish
    } else {
        palette.bearish
    };
    let average_color: Hsla = rgb(crate::ui::theme::current_palette().intraday_average).into();

    paint_polyline(
        points.iter().map(|point| point.average),
        &x_of,
        &y_of,
        average_color,
        window,
    );
    paint_polyline(
        points.iter().map(|point| point.close),
        &x_of,
        &y_of,
        price_color,
        window,
    );

    // 最新价参考线与闪烁光点，让分时图在实时刷新时有明显的动态反馈。
    if let Some(last) = points.last() {
        let last_x = x_of(points.len() - 1);
        let last_y = y_of(last.close);
        let mut latest_line = price_color;
        latest_line.a = 0.45;
        window.paint_quad(fill(
            Bounds {
                origin: point(px(left), px(last_y - 0.5)),
                size: size(px(plot_width), px(1.0)),
            },
            latest_line,
        ));
        let phase = (Utc::now().timestamp_millis().rem_euclid(1200)) as f32 / 1200.0;
        let radius = 3.0 + 5.0 * phase;
        let mut halo = price_color;
        halo.a = (1.0 - phase) * 0.45;
        paint_diamond(last_x, last_y, radius, halo, window);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(last_x - 2.0), px(last_y - 2.0)),
                size: size(px(4.0), px(4.0)),
            },
            price_color,
        ));
    }

    // 标注当前可见区间内的最高价与最低价。
    let (high_index, low_index) = visible_extreme_indices(
        points.iter().map(|data| data.high),
        points.iter().map(|data| data.low),
    );
    let (high_y, low_y) = (
        high_index.map(|index| y_of(points[index].high)),
        low_index.map(|index| y_of(points[index].low)),
    );
    let (high_tag_y, low_tag_y) = tag_positions_for(bounds, high_y, low_y);
    if let Some(index) = high_index {
        paint_extreme_marker(
            bounds,
            plot_width,
            x_of(index),
            y_of(points[index].high),
            high_tag_y,
            true,
            format_extreme_label(true, &format_price_decimal(points[index].high_decimal)),
            palette.bullish,
            window,
            cx,
        );
    }
    if let Some(index) = low_index {
        paint_extreme_marker(
            bounds,
            plot_width,
            x_of(index),
            y_of(points[index].low),
            low_tag_y,
            false,
            format_extreme_label(false, &format_price_decimal(points[index].low_decimal)),
            palette.bearish,
            window,
            cx,
        );
    }

    let axis_skip: Vec<f32> =
        axis_skip_positions(high_index.map(|_| high_tag_y), low_index.map(|_| low_tag_y));
    paint_price_axis(
        bounds,
        plot_width,
        min_price,
        max_price,
        &y_of,
        &axis_skip,
        palette.axis,
        window,
        cx,
    );

    if let Some(index) = hover_index
        && let Some(x) = mapping.x_of(index)
    {
        let y = y_of(points[index].close);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            palette.crosshair,
        ));
        window.paint_quad(fill(
            Bounds {
                origin: point(px(left), px(y - 0.5)),
                size: size(px(plot_width), px(1.0)),
            },
            palette.crosshair,
        ));
    }
}

/// 绘制一个菱形光晕，用于最新价光点的脉冲动画。
fn paint_diamond(center_x: f32, center_y: f32, radius: f32, color: Hsla, window: &mut Window) {
    let mut builder = PathBuilder::fill();
    builder.move_to(point(px(center_x), px(center_y - radius)));
    builder.line_to(point(px(center_x + radius), px(center_y)));
    builder.line_to(point(px(center_x), px(center_y + radius)));
    builder.line_to(point(px(center_x - radius), px(center_y)));
    builder.close();
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

/// 绘制分时成交量柱状图。
pub(super) fn paint_intraday_volume(
    bounds: &Bounds<Pixels>,
    items: &[ExchangeKline],
    points: &[IntradayPoint],
    interval: KlineInterval,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
) {
    if items.is_empty() || points.is_empty() || items.len() != points.len() {
        return;
    }
    let Some(mapping) = mapping_for_bounds(bounds, items.len(), ChartMappingMode::Even) else {
        return;
    };
    let Some(geometry) = AxisGeometry::from_bounds(bounds, mapping, items, interval) else {
        return;
    };
    let left = geometry.left;
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    let plot_width = geometry.plot_width;

    paint_horizontal_grid(left, top, plot_width, height, 2, palette.grid, window);
    paint_vertical_grid(&geometry.ticks, top, height, palette.grid, window);

    let max_volume = points
        .iter()
        .map(|point| {
            if point.volume.is_finite() {
                point.volume
            } else {
                0.0
            }
        })
        .fold(0.0_f32, f32::max);
    let bar_width = intraday_volume_bar_width(plot_width, points.len());
    if max_volume > 0.0 && bar_width > 0.0 {
        let right = left + plot_width;
        for (index, data) in points.iter().enumerate() {
            let Some(center) = mapping.x_of(index) else {
                continue;
            };
            let volume = if data.volume.is_finite() {
                data.volume.max(0.0)
            } else {
                0.0
            };
            let x = clamp_bar_left(center, bar_width, left, right);
            let bar_height = (volume / max_volume * (height - 2.0)).max(f32::from(volume > 0.0));
            let color = if data.bullish {
                palette.bullish
            } else {
                palette.bearish
            };
            window.paint_quad(fill(
                Bounds {
                    origin: point(px(x), px(top + height - bar_height)),
                    size: size(px(bar_width), px(bar_height)),
                },
                color,
            ));
        }
    }
    if let Some(index) = hover_index
        && let Some(x) = mapping.x_of(index)
    {
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            palette.crosshair,
        ));
    }
}

/// 计算分时成交量柱宽：按相邻点间距取 60%，至少 1px，但不超过绘图区宽度。
///
/// 绘图区宽度非法或小于 1px 时返回 `0.0`，调用方应跳过柱体绘制，避免亚像素
/// 绘图区中的最小柱宽伸入右侧留白并越过画布边界。
pub(super) fn intraday_volume_bar_width(plot_width: f32, total: usize) -> f32 {
    if total == 0 || !plot_width.is_finite() || plot_width < 1.0 {
        return 0.0;
    }
    let spacing = if total > 1 {
        plot_width / (total - 1) as f32
    } else {
        plot_width
    };
    (spacing * 0.6).max(1.0).min(plot_width)
}

fn paint_polyline(
    values: impl Iterator<Item = f32>,
    x_of: &impl Fn(usize) -> f32,
    y_of: &impl Fn(f32) -> f32,
    color: Hsla,
    window: &mut Window,
) {
    let mut builder = PathBuilder::stroke(px(1.4));
    let mut count = 0_usize;
    for (index, value) in values.enumerate() {
        if !value.is_finite() {
            continue;
        }
        let point = point(px(x_of(index)), px(y_of(value)));
        if count == 0 {
            builder.move_to(point);
        } else {
            builder.line_to(point);
        }
        count += 1;
    }
    if count >= 2
        && let Ok(path) = builder.build()
    {
        window.paint_path(path, color);
    }
}

/// 返回序列中最高价与最低价所在的下标；忽略非有限值，空序列返回 `(None, None)`。
fn visible_extreme_indices(
    highs: impl Iterator<Item = f32>,
    lows: impl Iterator<Item = f32>,
) -> (Option<usize>, Option<usize>) {
    let highs: Vec<f32> = highs.collect();
    let lows: Vec<f32> = lows.collect();
    let mut high_index = None;
    let mut high_value = f32::NEG_INFINITY;
    for (index, value) in highs.iter().copied().enumerate() {
        if !value.is_finite() {
            continue;
        }
        if high_index.is_none() || value > high_value {
            high_value = value;
            high_index = Some(index);
        }
    }
    let mut low_index = None;
    let mut low_value = f32::INFINITY;
    for (index, value) in lows.iter().copied().enumerate() {
        if !value.is_finite() {
            continue;
        }
        if low_index.is_none() || value < low_value {
            low_value = value;
            low_index = Some(index);
        }
    }
    (high_index, low_index)
}

/// 计算最高价、最低价标签在右侧价格轴上的纵坐标，过近时上下错开。
fn tag_positions_for(
    bounds: &Bounds<Pixels>,
    high_y: Option<f32>,
    low_y: Option<f32>,
) -> (f32, f32) {
    let top = bounds.origin.y.as_f32();
    let bottom = top + bounds.size.height.as_f32();
    let max_y = (bottom - EXTREME_TAG_HEIGHT).max(top);
    let (Some(high_y), Some(low_y)) = (high_y, low_y) else {
        return (top, top);
    };
    let mut high = (high_y - EXTREME_TAG_HEIGHT / 2.0).clamp(top, max_y);
    let mut low = (low_y - EXTREME_TAG_HEIGHT / 2.0).clamp(top, max_y);
    let gap = EXTREME_TAG_HEIGHT + 2.0;
    if (low - high).abs() < gap {
        let center = (high + low) / 2.0;
        high = center - gap / 2.0;
        low = center + gap / 2.0;
        if high < top {
            high = top;
            low = (top + gap).min(max_y);
        }
        if low > max_y {
            low = max_y;
            high = (max_y - gap).max(top);
        }
    }
    (high, low)
}

/// 按可用宽度裁剪极值标签文本，超宽时保留前缀并追加省略号。
pub(super) fn fit_extreme_label(
    text: &str,
    max_width: f32,
    measure: &impl Fn(&str) -> f32,
) -> String {
    if !max_width.is_finite() || max_width <= 0.0 {
        return String::new();
    }
    if measure(text) <= max_width {
        return text.to_owned();
    }
    let ellipsis = "…";
    let mut fitted = String::new();
    for ch in text.chars() {
        let mut candidate = fitted.clone();
        candidate.push(ch);
        candidate.push_str(ellipsis);
        if measure(&candidate) > max_width {
            break;
        }
        fitted.push(ch);
    }
    if fitted.is_empty() {
        if measure(ellipsis) <= max_width {
            ellipsis.to_owned()
        } else {
            String::new()
        }
    } else {
        fitted.push_str(ellipsis);
        fitted
    }
}

/// 计算极值标签在右侧价格轴内的绘制起点；文本超出可用宽度时不绘制。
pub(super) fn extreme_label_text_x(tag_x: f32, tag_width: f32, text_width: f32) -> Option<f32> {
    if !tag_x.is_finite()
        || !tag_width.is_finite()
        || !text_width.is_finite()
        || tag_width <= 0.0
        || text_width < 0.0
        || text_width > tag_width
    {
        return None;
    }
    Some(tag_x + ((tag_width - text_width) / 2.0).max(0.0))
}

/// 极值标签（高/低）占据的纵向位置，价格轴刻度需避开这些位置。
fn axis_skip_positions(high_tag_y: Option<f32>, low_tag_y: Option<f32>) -> Vec<f32> {
    let mut skip = Vec::new();
    if let Some(y) = high_tag_y {
        skip.push(y);
    }
    if let Some(y) = low_tag_y {
        skip.push(y);
    }
    skip
}

/// 在图表右侧留白区绘制价格刻度标签（最高价到最低价 4 等分），
/// 与极值标签或彼此过近时自动跳过，避免遮挡。
#[allow(clippy::too_many_arguments)]
fn paint_price_axis(
    bounds: &Bounds<Pixels>,
    plot_width: f32,
    min_price: f32,
    max_price: f32,
    y_of: &impl Fn(f32) -> f32,
    skip_y: &[f32],
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let left = bounds.origin.x.as_f32();
    let width = bounds.size.width.as_f32();
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    let right = left + width;
    let gutter = width - plot_width;
    if gutter < 28.0
        || height <= 0.0
        || !min_price.is_finite()
        || !max_price.is_finite()
        || max_price <= min_price
    {
        return;
    }
    let font_size = px(crate::ui::theme::FONT_MIN);
    let line_height = px(crate::ui::theme::FONT_SM);
    let mut placed: Vec<f32> = Vec::new();
    for step in 0..=4 {
        let ratio = step as f32 / 4.0;
        let price = max_price - (max_price - min_price) * ratio;
        let y = y_of(price);
        if !y.is_finite() || y < top + 6.0 || y > top + height - 6.0 {
            continue;
        }
        if skip_y.iter().any(|skip| (skip - y).abs() < 14.0) {
            continue;
        }
        if placed.iter().any(|existing| (existing - y).abs() < 16.0) {
            continue;
        }
        placed.push(y);
        let label: SharedString = format!("{price:.2}").into();
        let run = TextRun {
            len: label.len(),
            font: Font::default(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(label, font_size, &[run], None);
        let text_width = line.width().as_f32();
        let x = (right - text_width - 4.0).max(left + plot_width + 2.0);
        let _ = line.paint(
            point(px(x), px(y - 7.0)),
            line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

/// 绘制成熟交易所风格的极值标记：
/// 绘图区细参考线 + 极值位置小三角指示 + 右侧价格轴上的实心价格标签。
#[allow(clippy::too_many_arguments)]
fn paint_extreme_marker(
    bounds: &Bounds<Pixels>,
    plot_width: f32,
    point_x: f32,
    price_y: f32,
    tag_y: f32,
    is_high: bool,
    text: String,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let left = bounds.origin.x.as_f32();
    let width = bounds.size.width.as_f32();
    let right = left + width;

    let mut line_color = color;
    line_color.a = 0.30;
    window.paint_quad(fill(
        Bounds {
            origin: point(px(left), px(price_y - 0.5)),
            size: size(px(plot_width), px(1.0)),
        },
        line_color,
    ));

    // 指向极值点的小三角：最高价朝下、最低价朝上。
    let mut builder = PathBuilder::fill();
    if is_high {
        builder.move_to(point(px(point_x), px(price_y - 1.0)));
        builder.line_to(point(px(point_x - 3.0), px(price_y - 5.5)));
        builder.line_to(point(px(point_x + 3.0), px(price_y - 5.5)));
    } else {
        builder.move_to(point(px(point_x), px(price_y + 1.0)));
        builder.line_to(point(px(point_x - 3.0), px(price_y + 5.5)));
        builder.line_to(point(px(point_x + 3.0), px(price_y + 5.5)));
    }
    builder.close();
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }

    // 右侧留白区的价格轴标签。
    let tag_x = left + plot_width + 2.0;
    let tag_width = right - tag_x - 2.0;
    if tag_width < 12.0 {
        return;
    }
    window.paint_quad(fill(
        Bounds {
            origin: point(px(tag_x), px(tag_y)),
            size: size(px(tag_width), px(EXTREME_TAG_HEIGHT)),
        },
        color,
    ));
    let font_size = px(crate::ui::theme::FONT_MIN);
    let text_color: Hsla = rgb(crate::ui::theme::current_palette().chart_tag_foreground).into();
    let measure_width = |value: &str| {
        let label: SharedString = value.to_owned().into();
        let run = TextRun {
            len: label.len(),
            font: Font::default(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(label, font_size, &[run], None)
            .width()
            .as_f32()
    };
    let fitted = fit_extreme_label(&text, tag_width, &measure_width);
    if fitted.is_empty() {
        return;
    }
    let label: SharedString = fitted.into();
    let run = TextRun {
        len: label.len(),
        font: Font::default(),
        color: text_color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(label, font_size, &[run], None);
    let text_width = line.width().as_f32();
    let Some(text_x) = extreme_label_text_x(tag_x, tag_width, text_width) else {
        return;
    };
    let _ = line.paint(
        point(px(text_x), px(tag_y + 1.0)),
        px(11.0),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

/// 绘制成交量柱状图，柱宽与上方 K 线槽位保持一致。
pub(super) fn paint_volume(
    bounds: &Bounds<Pixels>,
    items: &[ExchangeKline],
    interval: KlineInterval,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
) {
    let total = items.len();
    let Some(mapping) = mapping_for_bounds(bounds, total, ChartMappingMode::Slot) else {
        return;
    };
    let Some(geometry) = AxisGeometry::from_bounds(bounds, mapping, items, interval) else {
        return;
    };
    let (start, end) = mapping.visible_range(total);
    if start >= end {
        return;
    }
    let left = geometry.left;
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    let plot_width = geometry.plot_width;

    paint_horizontal_grid(left, top, plot_width, height, 4, palette.grid, window);
    paint_vertical_grid(&geometry.ticks, top, height, palette.grid, window);

    let max_volume = items[start..end]
        .iter()
        .map(|kline| kline_volume(kline.volume))
        .fold(0.0_f32, f32::max);
    if max_volume > 0.0 {
        let slot = CANDLE_SLOT_WIDTH;
        let gap = (slot * 0.1).min(1.0);
        let bar_width = (slot - gap).max(1.0);
        let max_bar_height = (height - 2.0).max(1.0);
        for (offset, kline) in items[start..end].iter().enumerate() {
            let index = start + offset;
            let Some(center) = mapping.x_of(index) else {
                continue;
            };
            let volume = kline_volume(kline.volume);
            let bar_height = (volume / max_volume * max_bar_height).max(f32::from(volume > 0.0));
            let x = center - slot / 2.0 + gap / 2.0;
            let color = if kline.close >= kline.open {
                palette.bullish
            } else {
                palette.bearish
            };
            window.paint_quad(fill(
                Bounds {
                    origin: point(px(x), px(top + height - bar_height)),
                    size: size(px(bar_width), px(bar_height)),
                },
                color,
            ));
        }
    }

    if let Some(index) = hover_index
        && let Some(center) = mapping.x_of(index)
    {
        window.paint_quad(fill(
            Bounds {
                origin: point(px(center - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            palette.crosshair,
        ));
    }
}

/// 计算 MACD 柱体宽度：K 线固定槽位半宽；分时按相邻点间距取半宽，
/// 并限制在 `[2, CANDLE_SLOT_WIDTH / 2]`，且不超过实际绘图区宽度。
///
/// 绘图区宽度非法或小于 1px 时返回 `0.0`，调用方应跳过柱体绘制，避免极窄画布越界。
pub(super) fn macd_histogram_bar_width(
    plot_width: f32,
    total: usize,
    mode: ChartMappingMode,
) -> f32 {
    if !plot_width.is_finite() || plot_width < 1.0 {
        return 0.0;
    }
    let max_bar_width = (CANDLE_SLOT_WIDTH * 0.5).max(2.0);
    let width = match mode {
        ChartMappingMode::Slot => max_bar_width,
        ChartMappingMode::Even => {
            if total <= 1 {
                max_bar_width
            } else {
                let spacing = plot_width / (total - 1) as f32;
                (spacing * 0.5).clamp(2.0, max_bar_width)
            }
        }
    };
    width.min(plot_width)
}

/// 把柱体左边界限制在绘图区 `[left, right]` 内，避免首尾柱体越出边界。
pub(super) fn clamp_bar_left(center: f32, bar_width: f32, left: f32, right: f32) -> f32 {
    let max_left = (right - bar_width).max(left);
    (center - bar_width / 2.0).clamp(left, max_left)
}

/// 绘制 MACD(12, 26, 9)：柱状图、DIF 线与 DEA 线。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_macd(
    bounds: &Bounds<Pixels>,
    items: &[ExchangeKline],
    macd: &MacdSeries,
    interval: KlineInterval,
    mode: ChartMappingMode,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
) {
    let total = macd.len().min(items.len());
    if total == 0 {
        return;
    }
    let Some(mapping) = mapping_for_bounds(bounds, total, mode) else {
        return;
    };
    let Some(geometry) = AxisGeometry::from_bounds(bounds, mapping, &items[..total], interval)
    else {
        return;
    };
    let (start, end) = mapping.visible_range(total);
    if start >= end {
        return;
    }
    let left = geometry.left;
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    let plot_width = geometry.plot_width;

    let max_abs = macd.dif[start..end]
        .iter()
        .chain(&macd.dea[start..end])
        .chain(&macd.histogram[start..end])
        .map(|value| if value.is_finite() { value.abs() } else { 0.0 })
        .fold(0.0_f32, f32::max)
        .max(1e-6);

    let center_y = top + height / 2.0;
    let scale = ((height / 2.0) - 2.0).max(1.0) / max_abs;
    let y_of = |value: f32| center_y - value * scale;

    paint_horizontal_grid(left, top, plot_width, height, 4, palette.grid, window);
    paint_vertical_grid(&geometry.ticks, top, height, palette.grid, window);

    let bar_width = macd_histogram_bar_width(geometry.plot_width, total, mode);
    let plot_right = left + geometry.plot_width;
    if bar_width > 0.0 {
        for (offset, raw_histogram) in macd.histogram[start..end].iter().enumerate() {
            let index = start + offset;
            let Some(center) = mapping.x_of(index) else {
                continue;
            };
            let histogram = if raw_histogram.is_finite() {
                *raw_histogram
            } else {
                0.0
            };
            let y = y_of(histogram).clamp(top, top + height);
            let bar_top = y.min(center_y);
            let bar_bottom = y.max(center_y);
            let color = if histogram >= 0.0 {
                palette.bullish
            } else {
                palette.bearish
            };
            let bar_left = clamp_bar_left(center, bar_width, left, plot_right);
            window.paint_quad(fill(
                Bounds {
                    origin: point(px(bar_left), px(bar_top)),
                    size: size(px(bar_width), px((bar_bottom - bar_top).max(1.0))),
                },
                color,
            ));
        }
    }

    paint_indicator_line(
        bounds,
        mapping,
        start..end,
        &macd.dif[..total],
        palette.dif,
        &y_of,
        window,
    );
    paint_indicator_line(
        bounds,
        mapping,
        start..end,
        &macd.dea[..total],
        palette.dea,
        &y_of,
        window,
    );

    paint_pane_crosshair(mapping, top, height, hover_index, palette.crosshair, window);
}

/// 绘制 RSI(14)：0-100 固定坐标，叠加 30/70 超卖超买参考线。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_rsi(
    bounds: &Bounds<Pixels>,
    items: &[ExchangeKline],
    rsi: &RsiSeries,
    interval: KlineInterval,
    mode: ChartMappingMode,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
) {
    let total = rsi.len().min(items.len());
    if total == 0 {
        return;
    }
    let Some(mapping) = mapping_for_bounds(bounds, total, mode) else {
        return;
    };
    let Some(geometry) = AxisGeometry::from_bounds(bounds, mapping, &items[..total], interval)
    else {
        return;
    };
    let (start, end) = mapping.visible_range(total);
    if start >= end {
        return;
    }
    let left = geometry.left;
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    let plot_width = geometry.plot_width;

    let y_of = |value: f32| {
        let value = if value.is_finite() { value } else { 50.0 };
        top + (100.0 - value.clamp(0.0, 100.0)) / 100.0 * height
    };

    paint_horizontal_grid(left, top, plot_width, height, 4, palette.grid, window);
    paint_vertical_grid(&geometry.ticks, top, height, palette.grid, window);
    for level in [RSI_OVERBOUGHT, RSI_OVERSOLD] {
        #[cfg(test)]
        paint_probe::record(HorizontalPaintKind::RsiReference, plot_width);
        let y = y_of(level);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(left), px(y - 0.5)),
                size: size(px(plot_width), px(1.0)),
            },
            palette.crosshair,
        ));
    }
    paint_indicator_line(
        bounds,
        mapping,
        start..end,
        &rsi.values[..total],
        palette.rsi,
        &y_of,
        window,
    );
    paint_pane_crosshair(mapping, top, height, hover_index, palette.crosshair, window);
}

fn paint_indicator_line(
    bounds: &Bounds<Pixels>,
    mapping: ChartMapping,
    range: std::ops::Range<usize>,
    values: &[f32],
    color: Hsla,
    y_of: &impl Fn(f32) -> f32,
    window: &mut Window,
) {
    if range.len() < 2 {
        return;
    }
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    let mut builder = PathBuilder::stroke(px(1.2));
    let mut count = 0_usize;
    for index in range {
        let Some(value) = values.get(index).copied() else {
            continue;
        };
        if !value.is_finite() {
            continue;
        }
        let Some(x) = mapping.x_of(index) else {
            continue;
        };
        let y = y_of(value).clamp(top, top + height);
        let point = point(px(x), px(y));
        if count == 0 {
            builder.move_to(point);
        } else {
            builder.line_to(point);
        }
        count += 1;
    }
    if count >= 2
        && let Ok(path) = builder.build()
    {
        window.paint_path(path, color);
    }
}

fn paint_pane_crosshair(
    mapping: ChartMapping,
    top: f32,
    height: f32,
    hover_index: Option<usize>,
    color: Hsla,
    window: &mut Window,
) {
    if let Some(index) = hover_index
        && let Some(center) = mapping.x_of(index)
    {
        window.paint_quad(fill(
            Bounds {
                origin: point(px(center - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            color,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::super::market_chart_height;
    use super::{
        AXIS_LABEL_GAP, AxisGeometry, AxisTick, CANDLE_SLOT_WIDTH, CHART_CARD_BORDER,
        CHART_CARD_GAP, CHART_CARD_PADDING, COMPACT_SECTION_MIN_HEIGHT, CandlePlot, ChartDataState,
        ChartDerivedData, ChartHeaderModel, ChartMappingMode, EXTREME_TAG_HEIGHT,
        ExchangeKlineSeries, HEADER_HEIGHT, HeaderTone, KLINE_RIGHT_GUTTER_RATIO,
        MACD_SECTION_HEIGHT, MIN_MAIN_CHART_HEIGHT, RSI_SECTION_HEIGHT, TIME_AXIS_HEIGHT,
        VOLUME_SECTION_HEIGHT, build_intraday_points, chart_body_height, chart_data_state,
        chart_layout, chart_layout_with_indicators, chart_plot_width, chart_time_label,
        clamp_bar_left, extreme_label_text_x, fit_extreme_label, format_change_percent,
        format_display_volume, format_extreme_label, format_macd_value, format_price_decimal,
        format_price_f32, format_rsi_value, format_volume_decimal, intraday_volume_bar_width,
        kline_price, kline_tick_margin, kline_volume, layout_axis_labels, macd_histogram_bar_width,
        price_range, tag_positions_for, visible_extreme_indices, visible_kline_count,
    };
    use chrono::{DateTime, TimeZone as _, Utc};
    use gpui_kit::{Bounds, Pixels, point, px, size};
    use rust_decimal::Decimal;
    use rust_decimal::prelude::FromPrimitive as _;
    use std::str::FromStr as _;
    use trade_domain::models::market::{ExchangeKline, KlineInterval};

    fn kline(open: &str, high: &str, low: &str, close: &str, volume: &str) -> ExchangeKline {
        ExchangeKline {
            open_time: DateTime::from_timestamp(1_766_044_800, 0).expect("valid timestamp"),
            open: Decimal::from_str(open).unwrap(),
            high: Decimal::from_str(high).unwrap(),
            low: Decimal::from_str(low).unwrap(),
            close: Decimal::from_str(close).unwrap(),
            volume: Decimal::from_str(volume).unwrap(),
        }
    }

    fn bounds(width: f32, height: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(100.0), px(20.0)),
            size: size(px(width), px(height)),
        }
    }

    #[test]
    fn formats_prices_and_volumes_with_trimmed_decimals() {
        assert_eq!(
            format_price_decimal(Decimal::from_str("44310.9900").unwrap()),
            "44310.99"
        );
        assert_eq!(
            format_price_decimal(Decimal::from_str("0.123456").unwrap()),
            "0.1234"
        );
        assert_eq!(format_price_decimal(Decimal::from_str("12").unwrap()), "12");
        assert_eq!(
            format_price_decimal(Decimal::from_str("-0.00001").unwrap()),
            "0"
        );
        assert_eq!(
            format_price_decimal(Decimal::from_str("-1.5000").unwrap()),
            "-1.5"
        );
        assert_eq!(
            format_volume_decimal(Decimal::from_str("100.2500").unwrap()),
            "100.25"
        );
        assert_eq!(format_price_f32(1.23456), "1.2345");
        assert_eq!(format_price_f32(44310.99), "44310.99");
        assert_eq!(format_price_f32(0.00001), "0");
        assert_eq!(format_price_f32(-0.0), "0");
        assert_eq!(format_price_f32(f32::NAN), "0");
        assert_eq!(format_price_f32(f32::INFINITY), "0");
    }

    #[test]
    fn formats_huge_decimal_without_scientific_notation() {
        let huge = Decimal::from_str("123456789012345678901234.5").unwrap();
        let text = format_price_decimal(huge);
        assert!(!text.contains('e') && !text.contains('E'));
        assert!(text.starts_with("123456789012345678901234.5"));
        assert_eq!(format_price_decimal(Decimal::MAX), Decimal::MAX.to_string());
    }

    #[test]
    fn formats_change_percent_with_sign_and_two_decimals() {
        assert_eq!(format_change_percent(1.234), "+1.23%");
        assert_eq!(format_change_percent(-0.5), "-0.50%");
        assert_eq!(format_change_percent(0.0), "+0.00%");
        assert_eq!(format_change_percent(-0.0), "+0.00%");
        assert_eq!(format_change_percent(f32::NAN), "+0.00%");
    }

    #[test]
    fn formats_extreme_and_indicator_labels() {
        assert_eq!(format_extreme_label(true, "44310.99"), "高 44310.99");
        assert_eq!(format_extreme_label(false, "0.5"), "低 0.50");
        assert_eq!(format_extreme_label(true, "439.9"), "高 439.90");
        assert_eq!(format_extreme_label(false, "440"), "低 440.00");
        assert_eq!(format_macd_value(1.23456), "1.2346");
        assert_eq!(format_macd_value(f32::NAN), "0.0000");
        assert_eq!(format_rsi_value(57.126), "57.13");
        assert_eq!(format_rsi_value(f32::INFINITY), "50.00");
    }

    #[test]
    fn formats_chart_time_labels_in_utc_by_interval() {
        let time = Utc.with_ymd_and_hms(2026, 12, 18, 8, 0, 0).unwrap();
        assert_eq!(chart_time_label(KlineInterval::OneMinute, time), "08:00");
        assert_eq!(chart_time_label(KlineInterval::FiveMinutes, time), "08:00");
        assert_eq!(
            chart_time_label(KlineInterval::FifteenMinutes, time),
            "08:00"
        );
        assert_eq!(
            chart_time_label(KlineInterval::OneHour, time),
            "12-18 08:00"
        );
        assert_eq!(
            chart_time_label(KlineInterval::FourHours, time),
            "12-18 08:00"
        );
        assert_eq!(chart_time_label(KlineInterval::OneDay, time), "12-18");
        let day_boundary = Utc.with_ymd_and_hms(2026, 12, 19, 0, 5, 0).unwrap();
        assert_eq!(
            chart_time_label(KlineInterval::OneMinute, day_boundary),
            "00:05"
        );
        assert_eq!(
            chart_time_label(KlineInterval::FifteenMinutes, day_boundary),
            "00:05"
        );
        assert_eq!(
            chart_time_label(KlineInterval::OneHour, day_boundary),
            "12-19 00:05"
        );
        assert_eq!(
            chart_time_label(KlineInterval::FourHours, day_boundary),
            "12-19 00:05"
        );
        assert_eq!(
            chart_time_label(KlineInterval::OneDay, day_boundary),
            "12-19"
        );
    }

    #[test]
    fn visible_count_grows_with_width_at_fixed_candle_width() {
        assert_eq!(
            visible_kline_count(80.0, 500),
            (80.0 / CANDLE_SLOT_WIDTH) as usize
        );
        assert_eq!(
            visible_kline_count(160.0, 500),
            (160.0 / CANDLE_SLOT_WIDTH) as usize
        );
        assert!(visible_kline_count(160.0, 500) > visible_kline_count(80.0, 500));
        assert_eq!(visible_kline_count(800.0, 10), 10);
        assert_eq!(visible_kline_count(0.0, 10), 0);
        assert_eq!(visible_kline_count(f32::NAN, 10), 0);
        assert_eq!(visible_kline_count(CANDLE_SLOT_WIDTH - 0.1, 10), 0);
        // 300 与 500 根数据在相同宽度下的可见槽位数只受可用宽度限制。
        assert_eq!(
            visible_kline_count(400.0, 300),
            visible_kline_count(400.0, 500)
        );
    }

    #[test]
    fn plot_width_keeps_right_gutter_and_guards_invalid_widths() {
        let width = 800.0;
        let plot = chart_plot_width(width).unwrap();
        assert!((plot - width * (1.0 - KLINE_RIGHT_GUTTER_RATIO)).abs() < 1e-4);
        assert_eq!(chart_plot_width(0.0), None);
        assert_eq!(chart_plot_width(-10.0), None);
        assert_eq!(chart_plot_width(f32::NAN), None);
        let tiny = chart_plot_width(4.0).unwrap();
        assert!(tiny > 0.0 && tiny <= 4.0);
    }

    #[test]
    fn layout_heights_are_identical_for_all_views() {
        let workspace_height = market_chart_height(1000.0);
        let body = chart_body_height(workspace_height).expect("workspace body height");
        let expected_body = workspace_height
            - CHART_CARD_PADDING * 2.0
            - CHART_CARD_BORDER * 2.0
            - CHART_CARD_GAP
            - HEADER_HEIGHT;
        assert!((body - expected_body).abs() < 1e-4);

        let layout = chart_layout(body).expect("layout fits workspace");
        assert_eq!(layout.time_axis_height, TIME_AXIS_HEIGHT);
        assert_eq!(layout.volume_section_height, VOLUME_SECTION_HEIGHT);
        assert_eq!(layout.macd_section_height, MACD_SECTION_HEIGHT);
        assert_eq!(layout.rsi_section_height, RSI_SECTION_HEIGHT);
        let fixed = layout.time_axis_height
            + layout.volume_section_height
            + layout.macd_section_height
            + layout.rsi_section_height;
        assert!((layout.main_height - (body - fixed)).abs() < 1e-4);
        assert!(layout.main_height >= MIN_MAIN_CHART_HEIGHT);
        assert_eq!(chart_layout(body), Some(layout));

        // 低于标称下限但仍在紧凑区间时返回紧凑布局，主图保持最小高度且总和等于主体。
        let compact = chart_layout(fixed + MIN_MAIN_CHART_HEIGHT - 0.1)
            .expect("just below nominal body should use compact layout");
        assert!(compact.main_height >= MIN_MAIN_CHART_HEIGHT);
        assert_eq!(compact.time_axis_height, TIME_AXIS_HEIGHT);
        assert!(compact.volume_section_height >= COMPACT_SECTION_MIN_HEIGHT);
        assert!(compact.volume_section_height <= VOLUME_SECTION_HEIGHT);
        assert!(compact.macd_section_height >= COMPACT_SECTION_MIN_HEIGHT);
        assert!(compact.macd_section_height <= MACD_SECTION_HEIGHT);
        assert!(compact.rsi_section_height >= COMPACT_SECTION_MIN_HEIGHT);
        assert!(compact.rsi_section_height <= RSI_SECTION_HEIGHT);
        let compact_total = compact.main_height
            + compact.time_axis_height
            + compact.volume_section_height
            + compact.macd_section_height
            + compact.rsi_section_height;
        assert!((compact_total - (fixed + MIN_MAIN_CHART_HEIGHT - 0.1)).abs() < 1e-3);

        // body=268 恰好回到固定标称副图高度。
        let at_nominal = chart_layout(fixed + MIN_MAIN_CHART_HEIGHT)
            .expect("nominal threshold layout should fit");
        assert_eq!(at_nominal.volume_section_height, VOLUME_SECTION_HEIGHT);
        assert_eq!(at_nominal.macd_section_height, MACD_SECTION_HEIGHT);
        assert_eq!(at_nominal.rsi_section_height, RSI_SECTION_HEIGHT);
        assert!((at_nominal.main_height - MIN_MAIN_CHART_HEIGHT).abs() < 1e-4);

        // 主体过矮或非法高度时降级为 None，避免副图溢出。
        assert_eq!(chart_layout(0.0), None);
        assert_eq!(chart_layout(-10.0), None);
        assert_eq!(chart_layout(f32::NAN), None);
        assert_eq!(chart_body_height(60.0), None);
        assert_eq!(chart_body_height(0.0), None);
        assert_eq!(chart_body_height(f32::NAN), None);
    }

    #[test]
    fn layout_uses_compact_indicator_sections_at_constrained_heights() {
        let compact_min_body =
            MIN_MAIN_CHART_HEIGHT + TIME_AXIS_HEIGHT + COMPACT_SECTION_MIN_HEIGHT * 3.0;
        assert!((compact_min_body - 166.0).abs() < 1e-4);
        let layout =
            chart_layout_with_indicators(compact_min_body, true).expect("compact min layout");
        assert_eq!(layout.time_axis_height, TIME_AXIS_HEIGHT);
        assert!((layout.main_height - MIN_MAIN_CHART_HEIGHT).abs() < 1e-4);
        assert!((layout.volume_section_height - COMPACT_SECTION_MIN_HEIGHT).abs() < 1e-4);
        assert!((layout.macd_section_height - COMPACT_SECTION_MIN_HEIGHT).abs() < 1e-4);
        assert!((layout.rsi_section_height - COMPACT_SECTION_MIN_HEIGHT).abs() < 1e-4);
        assert_eq!(
            chart_layout_with_indicators(compact_min_body - 0.1, true),
            None
        );

        for body in [166.0_f32, 218.0, 262.0, 267.9] {
            let layout = chart_layout_with_indicators(body, true).expect("compact layout");
            assert!(layout.main_height >= MIN_MAIN_CHART_HEIGHT);
            assert_eq!(layout.time_axis_height, TIME_AXIS_HEIGHT);
            assert!(
                layout.volume_section_height >= COMPACT_SECTION_MIN_HEIGHT - 1e-4
                    && layout.volume_section_height <= VOLUME_SECTION_HEIGHT + 1e-4
            );
            assert!(
                layout.macd_section_height >= COMPACT_SECTION_MIN_HEIGHT - 1e-4
                    && layout.macd_section_height <= MACD_SECTION_HEIGHT + 1e-4
            );
            assert!(
                layout.rsi_section_height >= COMPACT_SECTION_MIN_HEIGHT - 1e-4
                    && layout.rsi_section_height <= RSI_SECTION_HEIGHT + 1e-4
            );
            let total = layout.main_height
                + layout.time_axis_height
                + layout.volume_section_height
                + layout.macd_section_height
                + layout.rsi_section_height;
            assert!((total - body).abs() < 1e-3);
        }

        let nominal_min_body = TIME_AXIS_HEIGHT
            + VOLUME_SECTION_HEIGHT
            + MACD_SECTION_HEIGHT
            + RSI_SECTION_HEIGHT
            + MIN_MAIN_CHART_HEIGHT;
        let nominal = chart_layout_with_indicators(nominal_min_body, true).expect("nominal layout");
        assert!((nominal.main_height - MIN_MAIN_CHART_HEIGHT).abs() < 1e-4);
        assert_eq!(nominal.volume_section_height, VOLUME_SECTION_HEIGHT);
        assert_eq!(nominal.macd_section_height, MACD_SECTION_HEIGHT);
        assert_eq!(nominal.rsi_section_height, RSI_SECTION_HEIGHT);
        assert_eq!(chart_layout_with_indicators(112.0, true), None);
        assert_eq!(chart_layout_with_indicators(0.0, true), None);
        assert_eq!(chart_layout_with_indicators(-10.0, true), None);
        assert_eq!(chart_layout_with_indicators(f32::NAN, true), None);
    }

    #[test]
    fn layout_hides_indicator_sections_when_disabled() {
        let body = chart_body_height(market_chart_height(1000.0)).expect("workspace body height");
        let with_indicators = chart_layout_with_indicators(body, true).expect("layout with");
        let without_indicators = chart_layout_with_indicators(body, false).expect("layout without");

        assert_eq!(with_indicators.macd_section_height, MACD_SECTION_HEIGHT);
        assert_eq!(with_indicators.rsi_section_height, RSI_SECTION_HEIGHT);
        assert_eq!(without_indicators.time_axis_height, TIME_AXIS_HEIGHT);
        assert_eq!(
            without_indicators.volume_section_height,
            VOLUME_SECTION_HEIGHT
        );
        assert_eq!(without_indicators.macd_section_height, 0.0);
        assert_eq!(without_indicators.rsi_section_height, 0.0);
        assert!(
            (without_indicators.main_height
                - with_indicators.main_height
                - MACD_SECTION_HEIGHT
                - RSI_SECTION_HEIGHT)
                .abs()
                < 1e-4
        );

        let fixed_hidden = TIME_AXIS_HEIGHT + VOLUME_SECTION_HEIGHT;
        let min_hidden = fixed_hidden + MIN_MAIN_CHART_HEIGHT;
        assert!(chart_layout_with_indicators(min_hidden, false).is_some());
        assert_eq!(chart_layout_with_indicators(min_hidden - 0.1, false), None);
        // 隐藏指标后更矮的主体仍可布局；开启指标时相同的阈值仍会降级。
        assert!(min_hidden < fixed_hidden + MACD_SECTION_HEIGHT + RSI_SECTION_HEIGHT);
        assert_eq!(chart_layout_with_indicators(min_hidden, true), None);
    }

    #[test]
    fn layout_follows_constrained_card_height_and_degrades_when_too_short() {
        let workspace_height = market_chart_height(1000.0);
        let normal_body = chart_body_height(workspace_height).expect("normal body");
        let normal = chart_layout(normal_body).expect("normal layout");
        let fixed =
            TIME_AXIS_HEIGHT + VOLUME_SECTION_HEIGHT + MACD_SECTION_HEIGHT + RSI_SECTION_HEIGHT;

        // 模拟矮窗口或父容器压缩卡片高度：固定副图高度不变，仅主图收缩。
        for constrained_workspace in [workspace_height - 20.0, workspace_height - 30.0, 390.0] {
            let body = chart_body_height(constrained_workspace).expect("constrained body");
            let layout = chart_layout(body).expect("constrained layout");
            assert_eq!(layout.time_axis_height, TIME_AXIS_HEIGHT);
            assert_eq!(layout.volume_section_height, VOLUME_SECTION_HEIGHT);
            assert_eq!(layout.macd_section_height, MACD_SECTION_HEIGHT);
            assert_eq!(layout.rsi_section_height, RSI_SECTION_HEIGHT);
            assert!(layout.main_height < normal.main_height);
            assert!(layout.main_height >= MIN_MAIN_CHART_HEIGHT);
            assert!((layout.main_height + fixed - body).abs() < 1e-4);
        }

        let chrome =
            CHART_CARD_PADDING * 2.0 + CHART_CARD_BORDER * 2.0 + CHART_CARD_GAP + HEADER_HEIGHT;
        // 标称布局下限：工作区 386px（body=268）仍使用固定副图高度。
        let nominal_min_workspace = chrome + fixed + MIN_MAIN_CHART_HEIGHT;
        assert!((nominal_min_workspace - 386.0).abs() < 1e-4);
        let nominal_body = chart_body_height(nominal_min_workspace).expect("nominal min body");
        let nominal_layout = chart_layout(nominal_body).expect("nominal min layout");
        assert!((nominal_layout.main_height - MIN_MAIN_CHART_HEIGHT).abs() < 1e-4);
        assert_eq!(nominal_layout.volume_section_height, VOLUME_SECTION_HEIGHT);
        assert_eq!(nominal_layout.macd_section_height, MACD_SECTION_HEIGHT);
        assert_eq!(nominal_layout.rsi_section_height, RSI_SECTION_HEIGHT);

        // 紧凑布局下限：主图 40 + 时间轴 18 + 三个副图各 36 = 166 主体（工作区 284px）。
        let compact_min_body =
            MIN_MAIN_CHART_HEIGHT + TIME_AXIS_HEIGHT + COMPACT_SECTION_MIN_HEIGHT * 3.0;
        let compact_min_workspace = chrome + compact_min_body;
        assert!((compact_min_workspace - 284.0).abs() < 1e-4);
        let compact_min_layout = chart_body_height(compact_min_workspace)
            .and_then(chart_layout)
            .expect("compact min layout");
        assert!((compact_min_layout.main_height - MIN_MAIN_CHART_HEIGHT).abs() < 1e-4);
        assert!(
            (compact_min_layout.volume_section_height - COMPACT_SECTION_MIN_HEIGHT).abs() < 1e-4
        );
        assert!((compact_min_layout.macd_section_height - COMPACT_SECTION_MIN_HEIGHT).abs() < 1e-4);
        assert!((compact_min_layout.rsi_section_height - COMPACT_SECTION_MIN_HEIGHT).abs() < 1e-4);
        assert_eq!(
            chart_body_height(compact_min_workspace - 0.1).and_then(chart_layout),
            None
        );
    }

    #[test]
    fn macd_histogram_bars_stay_bounded_for_sparse_even_series() {
        let plot_width = chart_plot_width(686.0).expect("valid plot width");
        let slot_bar_width = CANDLE_SLOT_WIDTH * 0.5;
        for total in [0, 1, 2, 3, 5, 10, 500] {
            let width = macd_histogram_bar_width(plot_width, total, ChartMappingMode::Even);
            assert!(width >= 2.0 && width <= slot_bar_width);
        }
        assert_eq!(
            macd_histogram_bar_width(plot_width, 1, ChartMappingMode::Even),
            slot_bar_width
        );
        assert_eq!(
            macd_histogram_bar_width(plot_width, 2, ChartMappingMode::Even),
            slot_bar_width
        );
        assert_eq!(
            macd_histogram_bar_width(plot_width, 5, ChartMappingMode::Even),
            slot_bar_width
        );
        assert_eq!(
            macd_histogram_bar_width(plot_width, 500, ChartMappingMode::Even),
            ((plot_width / 499.0) * 0.5).clamp(2.0, slot_bar_width)
        );
        assert_eq!(
            macd_histogram_bar_width(plot_width, 500, ChartMappingMode::Slot),
            slot_bar_width
        );
        assert_eq!(
            macd_histogram_bar_width(f32::NAN, 2, ChartMappingMode::Even),
            0.0
        );
        assert_eq!(
            macd_histogram_bar_width(0.0, 2, ChartMappingMode::Even),
            0.0
        );
        assert_eq!(
            macd_histogram_bar_width(0.5, 1, ChartMappingMode::Even),
            0.0
        );

        // 1～2 点分时柱体同样被限制在绘图区左右边界内。
        let plot = CandlePlot::from_parts(100.0, 686.0);
        let mapping = plot.even_mapping(2).expect("valid mapping");
        let bar_width = macd_histogram_bar_width(plot_width, 2, ChartMappingMode::Even);
        let left = 100.0;
        let right = left + plot_width;
        for index in 0..2 {
            let center = mapping.x_of(index).expect("point x");
            let bar_left = clamp_bar_left(center, bar_width, left, right);
            assert!(bar_left >= left);
            assert!(bar_left + bar_width <= right + 1e-4);
        }

        // 极窄画布（width=2/3、单点序列）柱宽不得超过绘图区，绘制范围不越界。
        for canvas_width in [2.0_f32, 3.0] {
            let plot_width = chart_plot_width(canvas_width).expect("valid tiny plot width");
            for total in [1, 2, 500] {
                let bar_width = macd_histogram_bar_width(plot_width, total, ChartMappingMode::Even);
                assert!(bar_width > 0.0);
                assert!(bar_width <= plot_width);
                let mapping = CandlePlot::from_parts(100.0, canvas_width)
                    .even_mapping(total)
                    .expect("tiny even mapping");
                let right = 100.0 + plot_width;
                for index in 0..total {
                    let center = mapping.x_of(index).expect("point x");
                    let bar_left = clamp_bar_left(center, bar_width, 100.0, right);
                    assert!(bar_left >= 100.0);
                    assert!(bar_left + bar_width <= right + 1e-4);
                }
            }
        }
    }

    #[test]
    fn intraday_volume_bars_stay_bounded_for_subpixel_and_tiny_series() {
        // 亚像素绘图区跳过柱体，避免最小 1px 柱宽越过画布右边界。
        for canvas_width in [0.25_f32, 0.5, 0.75, 0.999] {
            let plot_width = chart_plot_width(canvas_width).expect("valid subpixel plot width");
            for total in [1, 2, 500] {
                assert_eq!(intraday_volume_bar_width(plot_width, total), 0.0);
            }
        }
        assert_eq!(intraday_volume_bar_width(0.0, 1), 0.0);
        assert_eq!(intraday_volume_bar_width(f32::NAN, 1), 0.0);
        assert_eq!(intraday_volume_bar_width(8.0, 0), 0.0);

        // 至少 1px 的绘图区仍可绘制，单点/多点柱宽均不得超出绘图区。
        for canvas_width in [1.0_f32, 2.0, 3.0, 8.0] {
            let plot_width = chart_plot_width(canvas_width).expect("valid tiny plot width");
            for total in [1, 2, 500] {
                let bar_width = intraday_volume_bar_width(plot_width, total);
                assert!(bar_width > 0.0);
                assert!(bar_width <= plot_width);
                let mapping = CandlePlot::from_parts(100.0, canvas_width)
                    .even_mapping(total)
                    .expect("tiny even mapping");
                let left = 100.0;
                let right = left + plot_width;
                for index in 0..total {
                    let center = mapping.x_of(index).expect("point x");
                    let bar_left = clamp_bar_left(center, bar_width, left, right);
                    assert!(bar_left >= left);
                    assert!(bar_left + bar_width <= right + 1e-4);
                }
            }
        }
    }

    #[test]
    fn narrow_canvas_keeps_slots_and_hover_inside_plot() {
        let tiny = CandlePlot::from_parts(100.0, 4.0);
        assert_eq!(tiny.hover_index(100.0, 10), None);
        assert_eq!(tiny.hover_index(107.0, 10), None);
        assert_eq!(tiny.hover_index_even(103.9, 1), Some(0));
        assert_eq!(tiny.hover_index_even(104.0, 1), None);

        // 宽度 9 时绘图区为 8，恰好容纳一根槽位，槽位右边界不与留白区重叠。
        let minimum = CandlePlot::from_parts(100.0, 9.0);
        assert_eq!(minimum.hover_index(107.9, 10), Some(9));
        assert_eq!(minimum.hover_index(108.0, 10), None);
    }

    #[test]
    fn maps_mouse_x_to_visible_kline_index() {
        let plot = CandlePlot::from_parts(100.0, 80.0 / (1.0 - KLINE_RIGHT_GUTTER_RATIO));
        // 可用绘图区 80，可见 10 根：最左侧落在第一根，最右侧落在最后一根。
        assert_eq!(plot.hover_index(100.0, 50), Some(40));
        assert_eq!(plot.hover_index(179.0, 50), Some(49));
        assert_eq!(plot.hover_index(95.0, 50), None);
        // 右侧预留空白区域与边界不触发悬停。
        assert_eq!(plot.hover_index(180.0, 50), None);
        assert_eq!(plot.hover_index(185.0, 50), None);
        assert_eq!(plot.hover_index(100.0, 0), None);
        assert_eq!(plot.hover_index(f32::NAN, 50), None);
    }

    #[test]
    fn mapping_x_of_and_hover_round_trip() {
        let plot = CandlePlot::from_parts(100.0, 800.0);
        let mapping = plot.slot_mapping(500).expect("valid mapping");
        for index in 420..500 {
            let x = mapping.x_of(index).expect("visible index has x");
            assert_eq!(mapping.hover_index(x), Some(index));
        }
        assert_eq!(mapping.x_of(10), None);
        assert_eq!(mapping.hover_index(100.0 + 800.0), None);
    }

    #[test]
    fn maps_mouse_x_evenly_for_intraday_chart() {
        let plot = CandlePlot::from_parts(100.0, 200.0 / (1.0 - KLINE_RIGHT_GUTTER_RATIO));
        assert_eq!(plot.hover_index_even(100.0, 5), Some(0));
        assert_eq!(plot.hover_index_even(200.0, 5), Some(2));
        assert_eq!(plot.hover_index_even(299.0, 5), Some(4));
        assert_eq!(plot.hover_index_even(99.0, 5), None);
        // 右侧留白区域与边界不触发悬停。
        assert_eq!(plot.hover_index_even(300.0, 5), None);
        assert_eq!(plot.hover_index_even(301.0, 5), None);
        assert_eq!(plot.hover_index_even(150.0, 0), None);
        assert_eq!(plot.hover_index_even(150.0, 1), Some(0));
        assert_eq!(plot.hover_index_even(f32::NAN, 5), None);
    }

    #[test]
    fn even_mapping_x_of_matches_drawn_points() {
        let plot = CandlePlot::from_parts(100.0, 228.57143);
        let mapping = plot.even_mapping(5).expect("valid mapping");
        assert_eq!(mapping.x_of(0), Some(100.0));
        assert_eq!(mapping.x_of(4), Some(300.0));
        for index in 0..5 {
            let x = mapping.x_of(index).unwrap().min(299.9);
            assert_eq!(mapping.hover_index(x), Some(index));
        }
    }

    #[test]
    fn keeps_kline_axis_labels_sparse_and_shares_tick_x() {
        assert_eq!(kline_tick_margin(KlineInterval::OneMinute, 60), 12);
        assert_eq!(kline_tick_margin(KlineInterval::FiveMinutes, 60), 12);
        assert_eq!(kline_tick_margin(KlineInterval::FifteenMinutes, 60), 12);
        assert_eq!(kline_tick_margin(KlineInterval::OneHour, 60), 15);
        assert_eq!(kline_tick_margin(KlineInterval::FourHours, 60), 15);
        assert_eq!(kline_tick_margin(KlineInterval::OneDay, 60), 15);
        assert_eq!(kline_tick_margin(KlineInterval::OneMinute, 2), 1);

        let items: Vec<_> = (0..60)
            .map(|index| {
                let mut item = kline("10", "11", "9", "10", "1");
                item.open_time = DateTime::from_timestamp(1_766_044_800 + index * 60, 0).unwrap();
                item
            })
            .collect();
        let bounds = bounds(240.0, 120.0);
        let mapping = CandlePlot::from_bounds(&bounds)
            .slot_mapping(items.len())
            .unwrap();
        let geometry =
            AxisGeometry::from_bounds(&bounds, mapping, &items, KlineInterval::OneMinute).unwrap();
        assert_eq!(geometry.ticks.len(), 6);
        for tick in &geometry.ticks {
            assert!(tick.label.len() == 5);
        }
        let labels = layout_axis_labels(
            geometry.left,
            geometry.left + geometry.plot_width,
            &geometry.ticks,
            &|_, text| text.len() as f32 * 6.0,
        );
        for label in &labels {
            let tick = geometry
                .ticks
                .iter()
                .find(|tick| tick.x == label.tick_x)
                .unwrap();
            assert_eq!(tick.label, label.label);
            assert!(label.text_x >= geometry.left - 0.01);
            assert!(label.text_x + label.text_width <= geometry.left + geometry.plot_width + 0.01);
        }
        for pair in labels.windows(2) {
            assert!(pair[1].text_x >= pair[0].text_x + pair[0].text_width + AXIS_LABEL_GAP - 0.01);
        }
    }

    #[test]
    fn axis_labels_skip_crowded_ticks_and_clip_to_bounds() {
        let ticks = vec![
            AxisTick {
                x: 102.0,
                label: "08:00".to_owned(),
            },
            AxisTick {
                x: 110.0,
                label: "08:05".to_owned(),
            },
            AxisTick {
                x: 300.0,
                label: "08:10".to_owned(),
            },
        ];
        let labels = layout_axis_labels(100.0, 300.0, &ticks, &|_, _| 30.0);
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0].text_x, 100.0);
        assert!(labels[1].text_x + labels[1].text_width <= 300.0);
    }

    #[test]
    fn axis_labels_track_tick_index_for_duplicate_text() {
        let ticks = vec![
            AxisTick {
                x: 150.0,
                label: "08:00".to_owned(),
            },
            AxisTick {
                x: 400.0,
                label: "08:00".to_owned(),
            },
        ];
        let labels = layout_axis_labels(100.0, 500.0, &ticks, &|index, _| {
            if index == 0 { 30.0 } else { 60.0 }
        });
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0].tick_index, 0);
        assert_eq!(labels[0].text_width, 30.0);
        assert_eq!(labels[1].tick_index, 1);
        assert_eq!(labels[1].text_width, 60.0);
        assert!(labels[1].text_x + labels[1].text_width <= 500.0);
    }

    #[test]
    fn extreme_labels_fit_narrow_gutter_without_overflow() {
        let measure = |text: &str| text.chars().count() as f32 * 8.0;
        assert_eq!(
            fit_extreme_label("高 44310.99", 200.0, &measure),
            "高 44310.99"
        );
        let fitted = fit_extreme_label("高 12345678901234567890", 60.0, &measure);
        assert!(fitted.ends_with('…'));
        assert!(measure(&fitted) <= 60.0);
        assert_eq!(fit_extreme_label("高 1", 0.0, &measure), "");
        assert_eq!(fit_extreme_label("高 1", -5.0, &measure), "");
        assert_eq!(fit_extreme_label("高 1", 2.0, &measure), "");

        let tag_x = 700.0;
        let tag_width = 60.0;
        let width = measure(&fitted);
        let text_x = extreme_label_text_x(tag_x, tag_width, width).expect("fitted text fits");
        assert!(text_x >= tag_x);
        assert!(text_x + width <= tag_x + tag_width + 1e-4);
        assert_eq!(
            extreme_label_text_x(tag_x, tag_width, tag_width + 1.0),
            None
        );
    }

    #[test]
    fn negative_volume_display_and_derived_points_use_clean_value() {
        let items = [
            kline("10", "12", "9", "11", "-5"),
            kline("11", "13", "10", "12", "-1"),
        ];
        let points = build_intraday_points(&items);
        assert_eq!(points[0].volume, 0.0);
        assert_eq!(points[1].volume, 0.0);
        assert_eq!(kline_volume(Decimal::from(-5)), 0.0);
        assert_eq!(format_display_volume(Decimal::from(-5)), "0");
        assert_eq!(
            format_display_volume(Decimal::from_str("100.2500").unwrap()),
            "100.25"
        );
        let intraday =
            ChartHeaderModel::from_items(true, KlineInterval::OneMinute, &items, None).unwrap();
        assert_eq!(intraday.fields[3].value, "0");
        let kline_model =
            ChartHeaderModel::from_items(false, KlineInterval::OneMinute, &items, None).unwrap();
        assert_eq!(kline_model.fields[4].value, "0");
    }

    #[test]
    fn header_reuses_derived_points_and_kline_view_skips_intraday() {
        let items = [
            kline("10", "12", "9", "11", "5"),
            kline("11", "13", "10", "12", "6"),
        ];
        let intraday_derived = ChartDerivedData::from_items_for_view(&items, true);
        assert_eq!(intraday_derived.intraday.len(), items.len());
        let header = ChartHeaderModel::from_items_with_points(
            true,
            KlineInterval::OneMinute,
            &items,
            &intraday_derived.intraday,
            Some(0),
        )
        .unwrap();
        assert_eq!(header.fields[0].value, "11");
        assert!(
            ChartHeaderModel::from_items_with_points(
                true,
                KlineInterval::OneMinute,
                &items,
                &[],
                None
            )
            .is_none()
        );

        let kline_derived = ChartDerivedData::from_items_for_view(&items, false);
        assert!(kline_derived.intraday.is_empty());
        assert_eq!(kline_derived.macd.len(), items.len());
        assert_eq!(kline_derived.rsi.len(), items.len());
    }

    #[test]
    fn finds_visible_high_and_low_indices_ignoring_non_finite() {
        let (high, low) = visible_extreme_indices(
            [1.0_f32, 3.0, 2.0].into_iter(),
            [0.5_f32, 1.0, 0.2].into_iter(),
        );
        assert_eq!(high, Some(1));
        assert_eq!(low, Some(2));
        let (high, low) = visible_extreme_indices(
            [f32::NAN, 3.0, f32::INFINITY].into_iter(),
            [f32::NAN, 1.0, f32::NEG_INFINITY].into_iter(),
        );
        assert_eq!(high, Some(1));
        assert_eq!(low, Some(1));
        assert_eq!(
            visible_extreme_indices(std::iter::empty(), std::iter::empty()),
            (None, None)
        );
        assert_eq!(
            visible_extreme_indices(
                [f32::NAN, f32::INFINITY].into_iter(),
                [f32::NAN].into_iter()
            ),
            (None, None)
        );
    }

    #[test]
    fn price_range_handles_equal_and_invalid_bounds() {
        assert_eq!(price_range(10.0, 10.0), 1e-6);
        assert!(price_range(10.0, 10.0) > 0.0);
        assert_eq!(price_range(f32::NAN, 10.0), 1e-6);
        assert_eq!(price_range(10.0, f32::INFINITY), 1e-6);
        assert!((price_range(9.0, 10.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn extreme_tags_are_separated_and_clamped_inside_bounds() {
        let chart = bounds(240.0, 100.0);
        let top = chart.origin.y.as_f32();
        let bottom = top + 100.0;
        let (high, low) = tag_positions_for(&chart, Some(50.0), Some(52.0));
        assert!((low - high - (EXTREME_TAG_HEIGHT + 2.0)).abs() < 0.01);
        assert!(high >= top && low + EXTREME_TAG_HEIGHT <= bottom + 0.01);
        let (high, low) = tag_positions_for(&chart, Some(top), Some(top));
        assert!(high >= top);
        assert!(low + EXTREME_TAG_HEIGHT <= bottom + 0.01);
        assert!((low - high) >= EXTREME_TAG_HEIGHT + 2.0 - 0.01);
    }

    #[test]
    fn intraday_and_kline_share_lossless_price_precision() {
        let mut first = kline(
            "44310.9900",
            "44311.1200",
            "44310.5000",
            "44310.9900",
            "1.2500",
        );
        first.open_time = Utc.with_ymd_and_hms(2026, 12, 18, 8, 0, 0).unwrap();
        let mut second = kline(
            "44310.9900",
            "44311.1200",
            "44310.5000",
            "44310.9900",
            "1.2500",
        );
        second.open_time = Utc.with_ymd_and_hms(2026, 12, 18, 8, 1, 0).unwrap();
        let items = [first, second];

        let points = build_intraday_points(&items);
        assert_eq!(format_price_decimal(points[0].close_decimal), "44310.99");
        assert_eq!(format_price_decimal(points[0].average_decimal), "44310.99");
        assert_eq!(format_price_decimal(points[0].high_decimal), "44311.12");
        assert_eq!(
            format_extreme_label(true, &format_price_decimal(points[0].high_decimal)),
            "高 44311.12"
        );
        assert_eq!(
            format_extreme_label(false, &format_price_decimal(points[0].low_decimal)),
            "低 44310.50"
        );

        let intraday =
            ChartHeaderModel::from_items(true, KlineInterval::OneMinute, &items, None).unwrap();
        assert_eq!(intraday.fields[0].value, "44310.99");
        assert_eq!(intraday.fields[1].value, "44310.99");

        let kline_model =
            ChartHeaderModel::from_items(false, KlineInterval::OneMinute, &items, None).unwrap();
        assert_eq!(intraday.fields[0].value, kline_model.fields[3].value);
    }

    #[test]
    fn builds_intraday_points_with_cumulative_average() {
        let time = DateTime::from_timestamp(1_766_044_800, 0).unwrap();
        let make = |open: &str, close: &str, volume: &str| ExchangeKline {
            open_time: time,
            open: open.parse().unwrap(),
            high: close.parse().unwrap(),
            low: open.parse().unwrap(),
            close: close.parse().unwrap(),
            volume: volume.parse().unwrap(),
        };
        let items = vec![
            make("10", "10", "1"),
            make("10", "12", "3"),
            ExchangeKline {
                open_time: time,
                open: Decimal::from(12),
                high: Decimal::from(12),
                low: Decimal::from(11),
                close: Decimal::from(11),
                volume: Decimal::from(4),
            },
        ];
        let points = build_intraday_points(&items);
        assert_eq!(points.len(), 3);
        assert_eq!(points[0].close, 10.0);
        assert_eq!(points[0].average, 10.0);
        assert_eq!(points[1].average, 11.5);
        assert_eq!(points[2].average, 11.25);
        assert!(points[0].bullish);
        assert!(!points[2].bullish);
    }

    #[test]
    fn intraday_decimal_overflow_falls_back_and_resets_cumulative_state() {
        let time = DateTime::from_timestamp(1_766_044_800, 0).unwrap();
        let make = |open: Decimal, close: Decimal, volume: Decimal| ExchangeKline {
            open_time: time,
            open,
            high: close,
            low: open.min(close),
            close,
            volume,
        };
        let items = [
            make(Decimal::from(100), Decimal::from(100), Decimal::from(1)),
            make(Decimal::MAX, Decimal::MAX, Decimal::from(2)),
            make(Decimal::from(10), Decimal::from(10), Decimal::from(1)),
        ];

        let points = build_intraday_points(&items);
        let expected_fallback =
            Decimal::from_f32(points[1].average).expect("finite f32 average converts to Decimal");
        assert_eq!(points[1].average_decimal, expected_fallback);
        assert!(points[1].average_decimal > Decimal::from(100));
        assert!(points[1].average.is_finite());

        // 溢出后 f64 与 Decimal 累计同时重置，下一条普通数据重新收敛。
        assert_eq!(points[2].average, 10.0);
        assert_eq!(points[2].average_decimal, Decimal::from(10));
        let header = ChartHeaderModel::from_items_with_points(
            true,
            KlineInterval::OneMinute,
            &items,
            &points,
            Some(1),
        )
        .expect("header model");
        assert_eq!(
            header.fields[1].value,
            format_price_decimal(points[1].average_decimal)
        );
        assert_ne!(header.fields[1].value, "100");
    }

    #[test]
    fn intraday_change_percent_overflow_keeps_direction_and_scale() {
        let item = ExchangeKline {
            open_time: DateTime::from_timestamp(1_766_044_800, 0).unwrap(),
            open: Decimal::from(1),
            high: Decimal::MAX,
            low: Decimal::from(1),
            close: Decimal::MAX,
            volume: Decimal::from(1),
        };
        let items = [item];
        let points = build_intraday_points(&items);
        let header = ChartHeaderModel::from_items_with_points(
            true,
            KlineInterval::OneMinute,
            &items,
            &points,
            None,
        )
        .expect("header model");
        let change = &header.fields[2];
        assert_eq!(change.tone, HeaderTone::Bullish);
        assert!(change.value.starts_with('+'));
        assert_ne!(change.value, "+0.00%");
        assert!(change.value.ends_with('%'));
    }

    #[test]
    fn builds_header_model_for_intraday_and_kline() {
        let mut first = kline("10", "12", "9", "10", "100");
        first.open_time = Utc.with_ymd_and_hms(2026, 12, 18, 8, 0, 0).unwrap();
        let mut second = kline("10", "13", "9", "12", "200");
        second.open_time = Utc.with_ymd_and_hms(2026, 12, 18, 8, 1, 0).unwrap();
        let items = [first, second];

        let intraday =
            ChartHeaderModel::from_items(true, KlineInterval::OneMinute, &items, None).unwrap();
        assert_eq!(intraday.time_label, "08:01");
        let labels: Vec<_> = intraday.fields.iter().map(|f| f.label).collect();
        assert_eq!(labels, vec!["价", "均", "涨跌", "量"]);
        assert_eq!(intraday.fields[0].value, "12");
        assert_eq!(intraday.fields[2].value, "+20.00%");
        assert_eq!(intraday.fields[2].tone, HeaderTone::Bullish);
        assert_eq!(intraday.fields[3].value, "200");

        let hovered =
            ChartHeaderModel::from_items(true, KlineInterval::OneMinute, &items, Some(0)).unwrap();
        assert_eq!(hovered.time_label, "08:00");
        assert_eq!(hovered.fields[0].value, "10");
        assert_eq!(hovered.fields[2].value, "+0.00%");
        assert_eq!(hovered.fields[2].tone, HeaderTone::Bullish);
        let out_of_range =
            ChartHeaderModel::from_items(true, KlineInterval::OneMinute, &items, Some(99)).unwrap();
        assert_eq!(out_of_range, intraday);

        let kline_model =
            ChartHeaderModel::from_items(false, KlineInterval::OneHour, &items, Some(0)).unwrap();
        assert_eq!(kline_model.time_label, "12-18 08:00");
        let labels: Vec<_> = kline_model.fields.iter().map(|f| f.label).collect();
        assert_eq!(labels, vec!["开", "高", "低", "收", "量"]);
        assert_eq!(kline_model.fields[0].value, "10");
        assert_eq!(kline_model.fields[1].value, "12");
        assert_eq!(kline_model.fields[2].value, "9");
        assert_eq!(kline_model.fields[3].value, "10");
        assert_eq!(kline_model.fields[4].value, "100");
        assert!(ChartHeaderModel::from_items(true, KlineInterval::OneMinute, &[], None).is_none());
    }

    #[test]
    fn classifies_chart_data_states() {
        let series = |items: Vec<ExchangeKline>| ExchangeKlineSeries {
            exchange: "binance".to_owned(),
            symbol: "BTC-USDT".to_owned(),
            interval: KlineInterval::OneMinute,
            items,
            updated_at: DateTime::from_timestamp(1_766_044_800, 0).unwrap(),
        };
        let empty = series(Vec::new());
        let ready = series(vec![kline("1", "1", "1", "1", "1")]);
        assert_eq!(chart_data_state(None, None), ChartDataState::Loading);
        assert_eq!(chart_data_state(None, Some("boom")), ChartDataState::Failed);
        assert_eq!(chart_data_state(Some(&empty), None), ChartDataState::Empty);
        assert_eq!(chart_data_state(Some(&ready), None), ChartDataState::Ready);
        // 刷新失败但已有旧数据时仍保持 Ready，错误由页眉通知条提示。
        assert_eq!(
            chart_data_state(Some(&ready), Some("stale")),
            ChartDataState::Ready
        );
    }

    #[test]
    fn intraday_and_one_minute_share_indicators_and_layout() {
        let items: Vec<_> = (0..40)
            .map(|index| {
                let value = 100 + index;
                kline(
                    &value.to_string(),
                    &value.to_string(),
                    &value.to_string(),
                    &value.to_string(),
                    "1",
                )
            })
            .collect();
        let derived = ChartDerivedData::from_items(&items);
        assert_eq!(derived.intraday.len(), items.len());
        assert_eq!(derived.macd.len(), items.len());
        assert_eq!(derived.rsi.len(), items.len());
        let texts = derived.indicator_texts(39);
        assert_eq!(texts.dif, format_macd_value(derived.macd.dif[39]));
        assert_eq!(texts.rsi, format_rsi_value(derived.rsi.values[39]));
        // 分时与 1 分钟头部共享同一时间格式与指标派生结果。
        let intraday = ChartHeaderModel::from_items(true, KlineInterval::OneMinute, &items, None);
        let one_minute =
            ChartHeaderModel::from_items(false, KlineInterval::OneMinute, &items, None);
        assert_eq!(intraday.unwrap().time_label, one_minute.unwrap().time_label);
        let body = chart_body_height(market_chart_height(1000.0)).expect("workspace body height");
        let layout = chart_layout(body).expect("layout fits workspace");
        assert_eq!(chart_layout(body), Some(layout));
        for index in 0..items.len() {
            let texts = derived.indicator_texts(index);
            assert!(!texts.dif.contains("NaN"));
            assert!(!texts.rsi.contains("NaN"));
        }
    }

    #[test]
    fn short_and_degenerate_series_stay_finite() {
        let single = [kline("10", "10", "10", "10", "0")];
        let derived = ChartDerivedData::from_items(&single);
        assert_eq!(derived.macd.len(), 1);
        assert_eq!(derived.rsi.len(), 1);
        assert!(derived.macd.dif[0].is_finite());
        assert!(derived.rsi.values[0].is_finite());
        let texts = derived.indicator_texts(0);
        assert_eq!(texts.histogram, 0.0);
        assert!(!texts.macd.contains("NaN"));
        let plot = CandlePlot::from_parts(100.0, 240.0);
        // 绘图宽度 210，单根蜡烛靠右对齐：起点 302，宽 8。
        assert_eq!(plot.hover_index(301.9, 1), None);
        assert_eq!(plot.hover_index(302.0, 1), Some(0));
        assert_eq!(plot.hover_index(309.9, 1), Some(0));
        assert_eq!(plot.hover_index(310.0, 1), None);
        assert_eq!(plot.hover_index_even(100.0, 1), Some(0));
    }

    #[test]
    fn extreme_decimal_values_do_not_produce_non_finite_prices() {
        let huge = Decimal::from_str("79228162514264337593543950335").unwrap();
        let tiny = Decimal::from_str("-79228162514264337593543950335").unwrap();
        let value = kline_price(huge);
        assert!(value.is_finite());
        assert!(kline_price(tiny).is_finite());
    }
}
