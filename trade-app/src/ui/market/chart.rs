//! 行情 K 线绘制：坐标、蜡烛几何与时间轴标签。
//!
//! 该模块只负责把 K 线数据画成紧凑排列的蜡烛图，不涉及网络和面板状态。

use chrono::{DateTime, Utc};
use gpui_kit::*;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive as _;

use trade_domain::models::market::{ExchangeKline, KlineInterval};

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
/// 分时均价线颜色。
pub(super) const INTRADAY_AVERAGE_COLOR: u32 = 0xF0B90B;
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

    /// 按等宽时间轴把窗口横坐标映射为分时图数据点索引；右侧留白不触发悬停。
    pub(super) fn hover_index_even(&self, window_x: f32, total: usize) -> Option<usize> {
        let plot_width = kline_plot_width(self.width);
        if plot_width <= 0.0 || total == 0 {
            return None;
        }
        let relative = window_x - self.left;
        if relative < 0.0 || relative > plot_width {
            return None;
        }
        let index = if total == 1 {
            0.0
        } else {
            relative / plot_width * (total - 1) as f32
        };
        Some((index.round() as usize).min(total - 1))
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
    cx: &mut App,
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

    // 标注可见区间内的最高价与最低价：细参考线 + 极值点小三角 + 右侧价格轴标签。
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
        let x = start_left + (index as f32 + 0.5) * slot;
        let y = y_of(kline_price(visible[index].high));
        paint_extreme_marker(
            bounds,
            plot_width,
            x,
            y,
            high_tag_y,
            true,
            format!("高 {}", visible[index].high.normalize()),
            palette.bullish,
            window,
            cx,
        );
    }
    if let Some(index) = low_index {
        let x = start_left + (index as f32 + 0.5) * slot;
        let y = y_of(kline_price(visible[index].low));
        paint_extreme_marker(
            bounds,
            plot_width,
            x,
            y,
            low_tag_y,
            false,
            format!("低 {}", visible[index].low.normalize()),
            palette.bearish,
            window,
            cx,
        );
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

/// 分时图中的单个数据点。
#[derive(Clone, Copy, Default)]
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
    /// 该分钟是否上涨（收盘 >= 开盘）。
    pub(super) bullish: bool,
}

/// 从分钟 K 线构造分时图数据：收盘价、累计均价线与成交量。
pub(super) fn build_intraday_points(items: &[ExchangeKline]) -> Vec<IntradayPoint> {
    let mut cumulative_turnover = 0.0_f64;
    let mut cumulative_volume = 0.0_f64;
    items
        .iter()
        .map(|kline| {
            let close = kline_price(kline.close).max(0.0);
            let high = kline_price(kline.high).max(0.0);
            let low = kline_price(kline.low).max(0.0);
            let volume = kline_price(kline.volume).max(0.0);
            cumulative_turnover += f64::from(close) * f64::from(volume);
            cumulative_volume += f64::from(volume);
            let average = if cumulative_volume > 0.0 {
                (cumulative_turnover / cumulative_volume) as f32
            } else {
                close
            };
            IntradayPoint {
                close,
                high,
                low,
                average,
                volume,
                bullish: kline.close >= kline.open,
            }
        })
        .collect()
}

/// 绘制分时图：价格线、均价线与基准参考线。
pub(super) fn paint_intraday(
    bounds: &Bounds<Pixels>,
    points: &[IntradayPoint],
    baseline: Option<f32>,
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) {
    if points.is_empty() {
        return;
    }
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    // 与 K 线图保持一致：右侧预留留白，绘图区只占左侧部分宽度。
    let plot_width = kline_plot_width(width);

    let (mut min_price, mut max_price) =
        points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), point| {
            (
                lo.min(point.close).min(point.average),
                hi.max(point.close).max(point.average),
            )
        });
    if let Some(baseline) = baseline
        && baseline.is_finite()
    {
        min_price = min_price.min(baseline);
        max_price = max_price.max(baseline);
    }
    if !min_price.is_finite() || !max_price.is_finite() {
        return;
    }
    let range = (max_price - min_price).max(1e-6);
    let pad = height * 0.06;
    let plot_height = (height - pad * 2.0).max(1.0);
    let y_of = |price: f32| top + pad + (max_price - price) / range * plot_height;
    let x_of = |index: usize| {
        if points.len() <= 1 {
            left + plot_width / 2.0
        } else {
            left + index as f32 / (points.len() - 1) as f32 * plot_width
        }
    };

    paint_horizontal_grid(left, top, width, height, 4, palette.grid, window);
    for division in 1..4 {
        let x = left + plot_width * division as f32 / 4.0;
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            palette.grid,
        ));
    }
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
    let average_color: Hsla = rgb(INTRADAY_AVERAGE_COLOR).into();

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

    // 标注当前可见区间内的最高价与最低价：细参考线 + 极值点小三角 + 右侧价格轴标签。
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
        let x = x_of(index);
        let y = y_of(points[index].high);
        paint_extreme_marker(
            bounds,
            plot_width,
            x,
            y,
            high_tag_y,
            true,
            format!("高 {}", format_chart_price(points[index].high)),
            palette.bullish,
            window,
            cx,
        );
    }
    if let Some(index) = low_index {
        let x = x_of(index);
        let y = y_of(points[index].low);
        paint_extreme_marker(
            bounds,
            plot_width,
            x,
            y,
            low_tag_y,
            false,
            format!("低 {}", format_chart_price(points[index].low)),
            palette.bearish,
            window,
            cx,
        );
    }

    if let Some(index) = hover_index
        && index < points.len()
    {
        let x = x_of(index);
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
    points: &[IntradayPoint],
    palette: CandlePalette,
    hover_index: Option<usize>,
    window: &mut Window,
) {
    if points.is_empty() {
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
    let max_volume = points
        .iter()
        .map(|point| point.volume)
        .fold(0.0_f32, f32::max);
    if max_volume <= 0.0 {
        return;
    }
    paint_horizontal_grid(left, top, width, height, 2, palette.grid, window);
    let step = if points.len() > 1 {
        plot_width / (points.len() - 1) as f32
    } else {
        plot_width
    };
    let bar_width = (step * 0.6).max(1.0);
    for (index, data) in points.iter().enumerate() {
        let center = if points.len() <= 1 {
            left + plot_width / 2.0
        } else {
            left + index as f32 / (points.len() - 1) as f32 * plot_width
        };
        let x = (center - bar_width / 2.0).clamp(left, left + plot_width - bar_width);
        let bar_height =
            (data.volume / max_volume * (height - 2.0)).max(f32::from(data.volume > 0.0));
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
    if let Some(index) = hover_index
        && index < points.len()
    {
        let x = if points.len() <= 1 {
            left + plot_width / 2.0
        } else {
            left + index as f32 / (points.len() - 1) as f32 * plot_width
        };
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            palette.crosshair,
        ));
    }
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

/// 返回序列中最高价与最低价所在的下标；空序列返回 `(None, None)`。
fn visible_extreme_indices(
    highs: impl Iterator<Item = f32>,
    lows: impl Iterator<Item = f32>,
) -> (Option<usize>, Option<usize>) {
    let highs: Vec<f32> = highs.collect();
    let lows: Vec<f32> = lows.collect();
    if highs.is_empty() || lows.is_empty() {
        return (None, None);
    }
    let mut high_index = 0_usize;
    let mut high_value = f32::MIN;
    for (index, value) in highs.iter().copied().enumerate() {
        if value > high_value {
            high_value = value;
            high_index = index;
        }
    }
    let mut low_index = 0_usize;
    let mut low_value = f32::MAX;
    for (index, value) in lows.iter().copied().enumerate() {
        if value < low_value {
            low_value = value;
            low_index = index;
        }
    }
    (Some(high_index), Some(low_index))
}

fn format_chart_price(value: f32) -> String {
    let text = format!("{value:.4}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// 右侧价格轴极值标签高度。
const EXTREME_TAG_HEIGHT: f32 = 14.0;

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
    let label: SharedString = text.into();
    let font_size = px(9.);
    let run = TextRun {
        len: label.len(),
        font: Font::default(),
        color: rgb(0xFFFFFF).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(label, font_size, &[run], None);
    let text_width = line.width().as_f32();
    let text_x = tag_x + ((tag_width - text_width) / 2.0).max(2.0);
    let _ = line.paint(
        point(px(text_x), px(tag_y + 1.5)),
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
        CANDLE_SLOT_WIDTH, CandlePlot, build_intraday_points, kline_axis_label, kline_tick_margin,
        visible_extreme_indices, visible_kline_count,
    };
    use chrono::DateTime;
    use rust_decimal::Decimal;
    use trade_domain::models::market::{ExchangeKline, KlineInterval};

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

    #[test]
    fn maps_mouse_x_evenly_for_intraday_chart() {
        // 绘图区宽度固定为 200，右侧 1/8 为留白。
        let plot = CandlePlot {
            left: 100.0,
            width: 200.0 / (1.0 - super::KLINE_RIGHT_GUTTER_RATIO),
        };
        assert_eq!(plot.hover_index_even(100.0, 5), Some(0));
        assert_eq!(plot.hover_index_even(200.0, 5), Some(2));
        assert_eq!(plot.hover_index_even(300.0, 5), Some(4));
        assert_eq!(plot.hover_index_even(99.0, 5), None);
        // 右侧留白区域不触发悬停。
        assert_eq!(plot.hover_index_even(301.0, 5), None);
        assert_eq!(plot.hover_index_even(150.0, 0), None);
        assert_eq!(plot.hover_index_even(150.0, 1), Some(0));
    }

    #[test]
    fn finds_visible_high_and_low_indices() {
        let (high, low) = visible_extreme_indices(
            [1.0_f32, 3.0, 2.0].into_iter(),
            [0.5_f32, 1.0, 0.2].into_iter(),
        );
        assert_eq!(high, Some(1));
        assert_eq!(low, Some(2));
        assert_eq!(
            visible_extreme_indices(std::iter::empty(), std::iter::empty()),
            (None, None)
        );
    }

    #[test]
    fn builds_intraday_points_with_cumulative_average() {
        let time = DateTime::from_timestamp(1_766_044_800, 0).expect("sample timestamp is valid");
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
        // (10*1 + 12*3) / (1 + 3) = 11.5
        assert_eq!(points[1].average, 11.5);
        // (10*1 + 12*3 + 11*4) / (1 + 3 + 4) = 11.25
        assert_eq!(points[2].average, 11.25);
        assert!(points[0].bullish);
        assert!(!points[2].bullish);
    }
}
