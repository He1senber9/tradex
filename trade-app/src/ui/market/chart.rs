//! 行情 K 线绘制：坐标、蜡烛几何与时间轴标签。
//!
//! 该模块只负责把 K 线数据画成紧凑排列的蜡烛图，不涉及网络和面板状态。

use chrono::{DateTime, Utc};
use gpui_kit::*;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive as _;

use trade_core::models::market::{ExchangeKline, KlineInterval};

use super::indicators::{MacdSeries, RsiSeries};

/// 单根 K 线的固定槽位宽度（像素）。
///
/// 窗口变宽时不放大蜡烛，而是显示更多历史 K 线。
pub(super) const CANDLE_SLOT_WIDTH: f32 = 8.0;
/// K 线图右侧预留的空白区域占图表宽度的比例（八分之一）。
pub(super) const KLINE_RIGHT_GUTTER_RATIO: f32 = 0.125;
/// 主流交易所 MACD 配色：DIF 使用黄色，DEA 使用紫色。
pub(super) const MACD_DIF_COLOR: u32 = 0xF0B90B;
pub(super) const MACD_DEA_COLOR: u32 = 0xB15DFF;
/// RSI 曲线颜色。
pub(super) const RSI_COLOR: u32 = 0x4FA8FF;
/// RSI 超买 / 超卖参考线。
pub(super) const RSI_OVERBOUGHT: f32 = 70.0;
pub(super) const RSI_OVERSOLD: f32 = 30.0;

/// 返回扣除右侧留白后的实际绘图区宽度。
pub(super) fn kline_plot_width(width: f32) -> f32 {
    (width * (1.0 - KLINE_RIGHT_GUTTER_RATIO)).max(CANDLE_SLOT_WIDTH)
}

/// 根据可用宽度和总数据量计算当前可见的 K 线根数。
pub(super) fn visible_kline_count(width: f32, total: usize) -> usize {
    if total == 0 || width <= 0.0 {
        return 0;
    }
    let fit = (width / CANDLE_SLOT_WIDTH).floor() as usize;
    fit.clamp(1, total)
}

/// 画布布局信息，供鼠标悬停时把窗口坐标换算为 K 线索引。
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

    /// 返回窗口横坐标命中的 K 线索引；在蜡烛区域外返回 `None`。
    pub(super) fn hover_index(&self, window_x: f32, total: usize) -> Option<usize> {
        let plot_width = self.width * (1.0 - KLINE_RIGHT_GUTTER_RATIO);
        if plot_width <= 0.0 || total == 0 {
            return None;
        }
        let visible = visible_kline_count(plot_width, total);
        if visible == 0 {
            return None;
        }
        let total_width = visible as f32 * CANDLE_SLOT_WIDTH;
        let start_left = self.left + (plot_width - total_width).max(0.0);
        let relative = window_x - start_left;
        if relative < 0.0 || relative >= total_width {
            return None;
        }
        let offset = (relative / CANDLE_SLOT_WIDTH).floor() as usize;
        Some(total - visible + offset.min(visible - 1))
    }
}

/// 根据周期格式化 K 线横轴时间标签。
pub(super) fn kline_axis_label(interval: KlineInterval, time: DateTime<Utc>) -> String {
    match interval {
        KlineInterval::OneMinute | KlineInterval::FiveMinutes => time.format("%H:%M").to_string(),
        KlineInterval::OneHour => time.format("%m-%d %H:%M").to_string(),
        KlineInterval::OneDay => time.format("%m-%d").to_string(),
    }
}

pub(super) fn kline_price(value: Decimal) -> f32 {
    value.to_f32().unwrap_or_default()
}

/// 根据周期和 K 线数量计算横轴标签步长，避免底部时间标签过密。
///
/// 分钟周期保留约 5 个标签，小时周期标签较长，只保留约 4 个。
pub(super) fn kline_tick_margin(interval: KlineInterval, count: usize) -> usize {
    let target = match interval {
        KlineInterval::OneMinute | KlineInterval::FiveMinutes => 5,
        KlineInterval::OneHour => 4,
        KlineInterval::OneDay => 4,
    };
    (count / target).max(1)
}

/// K 线与指标绘制使用的主题颜色。
#[derive(Clone, Copy)]
pub(super) struct CandlePalette {
    pub(super) bullish: Hsla,
    pub(super) bearish: Hsla,
    pub(super) grid: Hsla,
    pub(super) crosshair: Hsla,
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
) {
    if items.is_empty() {
        return;
    }
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    if width <= 0.0 || height <= 0.0 {
        return;
    }

    let plot_width = kline_plot_width(width);
    let visible_count = visible_kline_count(plot_width, items.len());
    let visible = &items[items.len() - visible_count..];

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
    let range = (max_price - min_price).max(1e-6);
    let pad = height * 0.06;
    let plot_height = (height - pad * 2.0).max(1.0);
    let y_of = |price: f32| top + pad + (max_price - price) / range * plot_height;

    // 蜡烛宽度固定，剩余不足一个槽位的宽度留在左侧，整体靠右对齐最新行情。
    let slot = CANDLE_SLOT_WIDTH;
    let total_width = visible_count as f32 * slot;
    let start_left = left + (plot_width - total_width).max(0.0);

    // 背景网格先行绘制，避免遮挡蜡烛；水平网格对应价格区间，垂直网格与
    // 时间轴标签保持同一套稀疏步长，让空白区域有明确参考线。
    paint_horizontal_grid(left, top, width, height, 4, palette.grid, window);
    paint_vertical_grid(
        left,
        top,
        width,
        height,
        start_left,
        visible_count,
        items.len(),
        interval,
        palette.grid,
        window,
    );
    // 仅保留极窄间隙：主流程图上蜡烛紧挨着，但仍能区分相邻两根。
    let gap = (slot * 0.1).min(1.0);
    let body_width = (slot - gap).max(1.0);

    for (index, kline) in visible.iter().enumerate() {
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

        let center = start_left + (index as f32 + 0.5) * slot;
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
        let body_left = start_left + index as f32 * slot + gap / 2.0;
        window.paint_quad(fill(
            Bounds {
                origin: point(px(body_left), px(body_top)),
                size: size(px(body_width), px(body_bottom - body_top)),
            },
            color,
        ));
    }

    // 悬停十字线与长桥行情一致：竖线定位蜡烛，横线定位收盘价。
    if let Some(hover_index) = hover_index
        && hover_index >= items.len() - visible_count
        && hover_index < items.len()
    {
        let relative_index = hover_index - (items.len() - visible_count);
        let center = start_left + (relative_index as f32 + 0.5) * slot;
        let close_y = y_of(kline_price(items[hover_index].close));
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

/// 绘制成交量柱状图，柱宽与上方 K 线槽位保持一致。
pub(super) fn paint_volume(
    bounds: &Bounds<Pixels>,
    items: &[ExchangeKline],
    interval: KlineInterval,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
) {
    if items.is_empty() {
        return;
    }
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let plot_width = kline_plot_width(width);
    let visible_count = visible_kline_count(plot_width, items.len());
    if visible_count == 0 {
        return;
    }
    let visible = &items[items.len() - visible_count..];
    let max_volume = visible
        .iter()
        .map(|kline| kline_price(kline.volume))
        .fold(0.0_f32, f32::max);
    if max_volume <= 0.0 {
        return;
    }

    let slot = CANDLE_SLOT_WIDTH;
    let total_width = visible_count as f32 * slot;
    let start_left = left + (plot_width - total_width).max(0.0);

    paint_horizontal_grid(left, top, width, height, 4, palette.grid, window);
    paint_vertical_grid(
        left,
        top,
        width,
        height,
        start_left,
        visible_count,
        items.len(),
        interval,
        palette.grid,
        window,
    );

    let gap = (slot * 0.1).min(1.0);
    let bar_width = (slot - gap).max(1.0);
    let max_bar_height = (height - 2.0).max(1.0);

    for (index, kline) in visible.iter().enumerate() {
        let volume = kline_price(kline.volume).max(0.0);
        let bar_height = (volume / max_volume * max_bar_height).max(f32::from(volume > 0.0));
        let x = start_left + index as f32 * slot + gap / 2.0;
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

    paint_pane_crosshair(
        left,
        top,
        width,
        height,
        start_left,
        visible_count,
        items.len(),
        hover_index,
        palette.crosshair,
        window,
    );
}

/// 绘制 MACD(12, 26, 9)：柱状图、DIF 线与 DEA 线。
pub(super) fn paint_macd(
    bounds: &Bounds<Pixels>,
    macd: &MacdSeries,
    interval: KlineInterval,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
) {
    let total = macd.len();
    if total == 0 {
        return;
    }
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let plot_width = kline_plot_width(width);
    let visible_count = visible_kline_count(plot_width, total);
    if visible_count == 0 {
        return;
    }
    let start = total - visible_count;
    let max_abs = macd.dif[start..]
        .iter()
        .chain(&macd.dea[start..])
        .chain(&macd.histogram[start..])
        .map(|value| value.abs())
        .fold(0.0_f32, f32::max)
        .max(1e-6);

    let center_y = top + height / 2.0;
    let scale = ((height / 2.0) - 2.0).max(1.0) / max_abs;
    let y_of = |value: f32| center_y - value * scale;

    let slot = CANDLE_SLOT_WIDTH;
    let total_width = visible_count as f32 * slot;
    let start_left = left + (plot_width - total_width).max(0.0);
    paint_horizontal_grid(left, top, width, height, 4, palette.grid, window);
    paint_vertical_grid(
        left,
        top,
        width,
        height,
        start_left,
        visible_count,
        total,
        interval,
        palette.grid,
        window,
    );
    let bar_width = (slot * 0.5).max(2.0);
    for (offset, histogram) in macd.histogram[start..].iter().copied().enumerate() {
        let center = start_left + (offset as f32 + 0.5) * slot;
        let y = y_of(histogram).clamp(top, top + height);
        let bar_top = y.min(center_y);
        let bar_bottom = y.max(center_y);
        let color = if histogram >= 0.0 {
            palette.bullish
        } else {
            palette.bearish
        };
        window.paint_quad(fill(
            Bounds {
                origin: point(px(center - bar_width / 2.0), px(bar_top)),
                size: size(px(bar_width), px((bar_bottom - bar_top).max(1.0))),
            },
            color,
        ));
    }

    paint_indicator_line(
        bounds,
        start_left,
        slot,
        &macd.dif[start..],
        palette.dif,
        &y_of,
        window,
    );
    paint_indicator_line(
        bounds,
        start_left,
        slot,
        &macd.dea[start..],
        palette.dea,
        &y_of,
        window,
    );

    paint_pane_crosshair(
        left,
        top,
        width,
        height,
        start_left,
        visible_count,
        total,
        hover_index,
        palette.crosshair,
        window,
    );
}

/// 绘制 RSI(14)：0-100 固定坐标，叠加 30/70 超卖超买参考线。
pub(super) fn paint_rsi(
    bounds: &Bounds<Pixels>,
    rsi: &RsiSeries,
    interval: KlineInterval,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
) {
    let total = rsi.len();
    if total == 0 {
        return;
    }
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let plot_width = kline_plot_width(width);
    let visible_count = visible_kline_count(plot_width, total);
    if visible_count == 0 {
        return;
    }
    let start = total - visible_count;
    let y_of = |value: f32| top + (100.0 - value.clamp(0.0, 100.0)) / 100.0 * height;

    let slot = CANDLE_SLOT_WIDTH;
    let total_width = visible_count as f32 * slot;
    let start_left = left + (plot_width - total_width).max(0.0);
    paint_horizontal_grid(left, top, width, height, 4, palette.grid, window);
    paint_vertical_grid(
        left,
        top,
        width,
        height,
        start_left,
        visible_count,
        total,
        interval,
        palette.grid,
        window,
    );
    for level in [RSI_OVERBOUGHT, RSI_OVERSOLD] {
        let y = y_of(level);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(left), px(y - 0.5)),
                size: size(px(width), px(1.0)),
            },
            palette.crosshair,
        ));
    }
    paint_indicator_line(
        bounds,
        start_left,
        slot,
        &rsi.values[start..],
        palette.rsi,
        &y_of,
        window,
    );
    paint_pane_crosshair(
        left,
        top,
        width,
        height,
        start_left,
        visible_count,
        total,
        hover_index,
        palette.crosshair,
        window,
    );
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

/// 按稀疏时间刻度绘制垂直参考线，覆盖整个图表背景（包括右侧留白区域）。
///
/// 参考线与时间轴标签使用同一稀疏步长，并从最新一根 K 线的刻度向左右延展，
/// 因此右侧留白区域也会延续背景网格，而蜡烛本身仍只渲染在扣除留白后的区域。
#[allow(clippy::too_many_arguments)]
fn paint_vertical_grid(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    start_left: f32,
    visible_count: usize,
    total: usize,
    interval: KlineInterval,
    color: Hsla,
    window: &mut Window,
) {
    if visible_count == 0 || total == 0 || width <= 0.0 || height <= 0.0 {
        return;
    }
    let margin = kline_tick_margin(interval, visible_count);
    let step = margin as f32 * CANDLE_SLOT_WIDTH;
    let latest_center = start_left + (visible_count as f32 - 0.5) * CANDLE_SLOT_WIDTH;
    let first_offset = ((left - latest_center) / step).ceil() as i64;
    let last_offset = ((left + width - latest_center) / step).floor() as i64;
    for offset in first_offset..=last_offset {
        let center = latest_center + offset as f32 * step;
        if center < left || center > left + width {
            continue;
        }
        window.paint_quad(fill(
            Bounds {
                origin: point(px(center - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            color,
        ));
    }
}

fn paint_indicator_line(
    bounds: &Bounds<Pixels>,
    start_left: f32,
    slot: f32,
    values: &[f32],
    color: Hsla,
    y_of: &impl Fn(f32) -> f32,
    window: &mut Window,
) {
    if values.len() < 2 {
        return;
    }
    let top = bounds.origin.y.as_f32();
    let height = bounds.size.height.as_f32();
    let mut builder = PathBuilder::stroke(px(1.2));
    for (index, value) in values.iter().enumerate() {
        let x = start_left + (index as f32 + 0.5) * slot;
        let y = y_of(*value).clamp(top, top + height);
        let point = point(px(x), px(y));
        if index == 0 {
            builder.move_to(point);
        } else {
            builder.line_to(point);
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_pane_crosshair(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    start_left: f32,
    visible_count: usize,
    total: usize,
    hover_index: Option<usize>,
    color: Hsla,
    window: &mut Window,
) {
    if let Some(index) = hover_index
        && index >= total - visible_count
        && index < total
    {
        let relative = index - (total - visible_count);
        let center = start_left + (relative as f32 + 0.5) * CANDLE_SLOT_WIDTH;
        window.paint_quad(fill(
            Bounds {
                origin: point(px(center - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            color,
        ));
        // 保持参数完整用于后续扩展水平参考线。
        let _ = (left, width);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CANDLE_SLOT_WIDTH, CandlePlot, kline_axis_label, kline_tick_margin, visible_kline_count,
    };
    use chrono::DateTime;
    use trade_core::models::market::KlineInterval;

    #[test]
    fn formats_kline_axis_labels_by_interval() {
        let time = DateTime::from_timestamp(1_766_044_800, 0).expect("sample timestamp is valid");
        assert_eq!(kline_axis_label(KlineInterval::OneMinute, time), "08:00");
        assert_eq!(kline_axis_label(KlineInterval::FiveMinutes, time), "08:00");
        assert_eq!(
            kline_axis_label(KlineInterval::OneHour, time),
            "12-18 08:00"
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
        // 窗口变宽显示更多 K 线，而不是拉宽蜡烛。
        assert!(visible_kline_count(160.0, 500) > visible_kline_count(80.0, 500));
        // 数据少于可容纳数量时返回全部数据，非法宽度返回 0。
        assert_eq!(visible_kline_count(800.0, 10), 10);
        assert_eq!(visible_kline_count(0.0, 10), 0);
    }

    #[test]
    fn maps_mouse_x_to_visible_kline_index() {
        let plot = CandlePlot {
            left: 100.0,
            width: 80.0 / (1.0 - super::KLINE_RIGHT_GUTTER_RATIO),
        };
        // 可见 10 根，最左侧窗口坐标落在第一根，最右侧落在最后一根。
        assert_eq!(plot.hover_index(100.0, 50), Some(40));
        assert_eq!(plot.hover_index(179.0, 50), Some(49));
        assert_eq!(plot.hover_index(95.0, 50), None);
        // 右侧预留空白区域不触发悬停。
        assert_eq!(plot.hover_index(185.0, 50), None);
    }

    #[test]
    fn keeps_kline_axis_labels_sparse() {
        // 60 根 K 线：分钟周期约 5 个标签，小时周期约 4 个。
        assert_eq!(kline_tick_margin(KlineInterval::OneMinute, 60), 12);
        assert_eq!(kline_tick_margin(KlineInterval::FiveMinutes, 60), 12);
        assert_eq!(kline_tick_margin(KlineInterval::OneHour, 60), 15);
        // 数据很少时至少每根都保留标签。
        assert_eq!(kline_tick_margin(KlineInterval::OneMinute, 2), 1);
    }
}
