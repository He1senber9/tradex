//! 行情报价面板。
//!
//! 顶部展示币安交易所的实时行情（默认 `BTC-USDT`，每 5 秒自动刷新）以及
//! `BTC-USDT` 的分时图与 1 分钟、5 分钟、15 分钟、1 小时、4 小时和日线 K 线图，
//! 下方展示分页行情列表，支持新建、编辑和删除报价。所有网络调用均通过
//! [`Context::spawn`] 在后台执行器中运行。

mod chart;
mod indicators;
mod table;

#[cfg(test)]
use gpui_kit::base::ElementExt as _;
#[cfg(test)]
use std::cell::RefCell;
use std::{cell::Cell, rc::Rc, str::FromStr, sync::Arc, time::Duration};

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::searchable_list::{
    SearchableListDelegate, SearchableListItem, SearchableVec,
};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::table::TableState;
use gpui_kit::component::{Disableable as _, IndexPath, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive as _;
use uuid::Uuid;

use trade_contract::models::{
    market::{
        CreateMarketQuoteRequest, ExchangeKlineSeries, ExchangeOrderBook, ExchangeOrderBookLevel,
        ExchangeTicker, UpdateMarketQuoteRequest,
    },
    order::OrderResponse,
    position::PositionResponse,
};
use trade_domain::models::{
    market::{ExchangeMarket, KlineInterval},
    order::{OrderSide, OrderStatus},
};

use crate::gateway::{GatewayError, MarketGateway, OrderGateway, PositionGateway};
use crate::ui::PanelStatus;
use crate::ui::observation::UiObservationExt as _;
use crate::ui::table::{PaginationState, paginated_table, pagination_controls};
use chart::{
    CHART_CARD_BORDER, CHART_CARD_GAP, CHART_CARD_PADDING, CandlePalette, CandlePlot,
    ChartDataState, ChartDerivedData, ChartHeaderModel, ChartMappingMode, DATA_ROW_HEIGHT,
    HEADER_HEIGHT, HEADER_TOP_ROW_HEIGHT, HeaderField, HeaderTone, SECTION_TITLE_HEIGHT,
    STATUS_SLOT_HEIGHT, chart_data_state, chart_layout_with_indicators, format_display_volume,
    kline_price, paint_candles, paint_intraday, paint_intraday_volume, paint_macd, paint_rsi,
    paint_time_axis, paint_volume,
};
use table::MarketRows;

const PAGE_SIZE: u32 = 10;
/// 行情页默认展示的交易所交易对。
const TICKER_SYMBOL: &str = "BTC-USDT";
/// 实时行情自动刷新间隔，避免过于频繁地消耗外部行情源配额。
const TICKER_REFRESH_INTERVAL: Duration = Duration::from_secs(2);
/// 分时图最新价光点动画帧间隔。
const INTRADAY_PULSE_INTERVAL: Duration = Duration::from_millis(400);
/// 行情页默认展示的 K 线周期。
const KLINE_INTERVALS: [KlineInterval; 6] = [
    KlineInterval::OneMinute,
    KlineInterval::FiveMinutes,
    KlineInterval::FifteenMinutes,
    KlineInterval::OneHour,
    KlineInterval::FourHours,
    KlineInterval::OneDay,
];
/// 每个周期默认拉取的 K 线根数。
const KLINE_LIMIT: u32 = 500;
/// 盘口默认拉取档位（单边）。
const ORDER_BOOK_LIMIT: u32 = 20;
/// 盘口刷新间隔，保持接近实时的盘口体验。
const ORDER_BOOK_REFRESH_INTERVAL: Duration = Duration::from_secs(1);
/// 盘口每侧最多展示档位。
const ORDER_BOOK_MAX_VISIBLE_LEVELS: usize = 10;
/// 订单簿单档行高。
const ORDER_BOOK_ROW_HEIGHT: f32 = 17.0;
/// 订单簿档位行文字字号（对应 `text_xs`）。
const ORDER_BOOK_LEVEL_FONT_SIZE: f32 = 12.0;
/// 订单簿“价差”说明文字字号（对应 `text_xs`）。
const ORDER_BOOK_SPREAD_FONT_SIZE: f32 = 12.0;
/// 订单簿中间当前价字号，需明显大于档位行与旧 `text_lg`（18px）。
const ORDER_BOOK_PRICE_FONT_SIZE: f32 = 22.0;
/// 订单簿标题行高度。
const ORDER_BOOK_TITLE_HEIGHT: f32 = 20.0;
/// 订单簿列头高度（含底部间距与边框）。
const ORDER_BOOK_HEADER_HEIGHT: f32 = 21.0;
/// 订单簿中间最新价行高度（随放大字号同步增大）。
const ORDER_BOOK_PRICE_ROW_HEIGHT: f32 = 40.0;
/// 订单簿卡片内边距。
const ORDER_BOOK_PADDING: f32 = 8.0;
/// 订单簿卡片边框宽度。
const ORDER_BOOK_BORDER: f32 = 1.0;
/// 订单簿卡片子项间距。
const ORDER_BOOK_GAP: f32 = 8.0;
/// 订单簿卡片除买卖盘行以外的固定垂直占用：
/// 标题 + 列头 + 价格行 + 上下内边距 + 边框 + 4 个子项间距。
const ORDER_BOOK_CHROME_HEIGHT: f32 = ORDER_BOOK_TITLE_HEIGHT
    + ORDER_BOOK_HEADER_HEIGHT
    + ORDER_BOOK_PRICE_ROW_HEIGHT
    + ORDER_BOOK_PADDING * 2.0
    + ORDER_BOOK_BORDER * 2.0
    + ORDER_BOOK_GAP * 4.0;
/// 订单簿卡片宽度。
const ORDER_BOOK_WIDTH: f32 = 240.0;
/// 顶部行情条“最新价”数值字号。
const TICKER_LATEST_PRICE_FONT_SIZE: f32 = 22.0;
/// 顶部行情条其他数值字段字号（对应 `text_sm`）。
const TICKER_OTHER_VALUE_FONT_SIZE: f32 = 14.0;
/// 顶部行情条“最新价”数值槽位宽度，超长价格在槽位内截断。
const TICKER_LATEST_PRICE_WIDTH: f32 = 144.0;
/// 买入/卖出面板固定高度（四行参数区 + 双大按钮 + 信息行）。
///
/// 设计估算 212px（允许区间 204–216px）；为在 960×760 最小窗口同时保留
/// 336px 图表工作区、底部面板常规 ≥64px 与告警横幅下 ≥32px，页面根纵向
/// 内边距取 6px、根间距取 3px，面板取 208px，使内容在面板内保留跨平台
/// 字体/控件度量差异所需的纵向余量。参数组保持分隔线 + 双侧 6px 间距，
/// 买卖按钮保持 36px，信息行保持 14px。
const TRADE_PANEL_HEIGHT: f32 = 208.0;
/// 下单面板最大内容宽度：宽屏下避免输入框与买卖按钮被无限拉宽（960 不受影响）。
const TRADE_PANEL_MAX_WIDTH: f32 = 760.0;
/// 设计允许的交易面板最终高度区间（含边界）。
#[cfg(test)]
const TRADE_PANEL_MIN_HEIGHT: f32 = 204.0;
#[cfg(test)]
const TRADE_PANEL_MAX_HEIGHT: f32 = 216.0;
/// 交易面板参数标签列宽。
const TRADE_PARAM_LABEL_WIDTH: f32 = 96.0;
/// 交易面板相邻参数组之间的垂直间距（与分隔线共同形成分组）。
const TRADE_PARAM_GROUP_GAP: f32 = 6.0;
/// 交易面板参数组分隔线高度。
const TRADE_PARAM_DIVIDER_HEIGHT: f32 = 1.0;
/// 交易面板比例按钮宽度（等宽且不随宽屏拉伸）。
const TRADE_PERCENT_BUTTON_WIDTH: f32 = 56.0;
/// 交易面板比例按钮间距。
const TRADE_PERCENT_GAP: f32 = 4.0;
/// 交易面板卡片内主区块间距与上下内边距。
const TRADE_PANEL_GAP: f32 = 6.0;
const TRADE_PANEL_PADDING_Y: f32 = 4.0;
/// 图表工作区最小高度，保证最小窗口下主图、成交量与 MACD/RSI 副图均可用。
///
/// 图表卡片 chrome 为 118px，受限主体高度（166..268px）下主图保持 40px、
/// 三个副图在 36px 最小高度与标称高度之间线性分配；760px 视口工作区 336px
/// （主体 218px）仍可绘制指标并给底部面板留出空间。
const MARKET_CHART_MIN_HEIGHT: f32 = 336.0;
/// 图表工作区约占窗口内容区高度的比例（约一半）。
const MARKET_CHART_HEIGHT_RATIO: f32 = 0.5;
/// 顶部/页面 chrome 估算（标题栏、页签、面板内边距、行情条、间距等）。
const MARKET_CHART_CHROME_HEIGHT: f32 = 140.0;
/// 窗口窄于此宽度时压缩 K 线头部交易对切换，避免布局裁剪工具栏。
const COMPACT_TOOLBAR_MAX_VIEWPORT_WIDTH: f32 = 1200.0;
/// 底部仓位/委托列表每页条数。
const BOTTOM_LIST_PAGE_SIZE: u32 = 20;

/// 底部信息区最小高度：标签行 24 + 内容区 ≥ 52（表头 28 + 可见一行）+ 内边距余量 8。
///
/// 960×760 最小窗口下底部「仓位 / 当前委托 / 行情报价」面板必须保留该高度，
/// 否则列表只剩表头甚至被压成细条（见 Issue #55）。
const MARKET_BOTTOM_PANEL_MIN_HEIGHT: f32 = 84.0;
/// 交易所错误横幅占用高度（含与相邻区块的间距）。
const EXCHANGE_ALERT_RESERVE_HEIGHT: f32 = 36.0;
/// 最小窗口下「图表工作区 + 底部信息区」之外不参与分配的固定纵向占用：
/// 标题栏 34 + 页面标签区 48 + 面板内边距/间距/行情条 63 + 交易面板 208 = 353。
const MARKET_FIXED_VERTICAL_CHROME: f32 = 353.0;
/// 布局预算下的图表工作区绝对下限（仍保证主图 40 + 成交量 + 时间轴可绘制）。
const MARKET_WORKSPACE_MIN_HEIGHT: f32 = 240.0;

/// 按窗口视口高度计算图表工作区高度：约占内容区一半，并保证最小可用高度。
pub(super) fn market_chart_height(viewport_height: f32) -> f32 {
    if !viewport_height.is_finite() || viewport_height <= 0.0 {
        return MARKET_CHART_MIN_HEIGHT;
    }
    ((viewport_height - MARKET_CHART_CHROME_HEIGHT) * MARKET_CHART_HEIGHT_RATIO)
        .max(MARKET_CHART_MIN_HEIGHT)
}

/// 计算实际渲染使用的图表工作区高度。
///
/// 在按视口比例取值（[`market_chart_height`]）的基础上，为底部信息区保留
/// [`MARKET_BOTTOM_PANEL_MIN_HEIGHT`]，并在交易所错误横幅出现时预留
/// [`EXCHANGE_ALERT_RESERVE_HEIGHT`]：最小窗口下由图表工作区让出空间，
/// 而不是把底部列表挤成细条。≥ 900px 视口不受影响。
pub(super) fn market_workspace_height(viewport_height: f32, alert_visible: bool) -> f32 {
    if !viewport_height.is_finite() || viewport_height <= 0.0 {
        return MARKET_CHART_MIN_HEIGHT;
    }
    let reserve = if alert_visible {
        EXCHANGE_ALERT_RESERVE_HEIGHT
    } else {
        0.0
    };
    let available_for_workspace =
        viewport_height - MARKET_FIXED_VERTICAL_CHROME - MARKET_BOTTOM_PANEL_MIN_HEIGHT - reserve;
    market_chart_height(viewport_height)
        .min(available_for_workspace)
        .max(MARKET_WORKSPACE_MIN_HEIGHT)
}

/// 按订单簿面板可用高度计算每侧可见档位数，避免半高工作区下盘口被裁剪。
pub(super) fn order_book_visible_levels(workspace_height: f32) -> usize {
    if !workspace_height.is_finite() || workspace_height <= 0.0 {
        return 0;
    }
    let available = workspace_height - ORDER_BOOK_CHROME_HEIGHT;
    if available <= 0.0 {
        return 0;
    }
    let per_side = (available / 2.0 / ORDER_BOOK_ROW_HEIGHT).floor();
    if per_side <= 0.0 {
        return 0;
    }
    (per_side as usize).min(ORDER_BOOK_MAX_VISIBLE_LEVELS)
}

/// 可切换的行情交易对。
#[derive(Clone, Copy)]
pub struct MarketSymbolOption {
    pub symbol: &'static str,
    pub display: &'static str,
}

const SPOT_SYMBOLS: [MarketSymbolOption; 2] = [
    MarketSymbolOption {
        symbol: "BTC-USDT",
        display: "BTC/USDT",
    },
    MarketSymbolOption {
        symbol: "BNB-USDT",
        display: "BNB/USDT",
    },
];
const SINGLE_BTC: [MarketSymbolOption; 1] = [SPOT_SYMBOLS[0]];
const SINGLE_SOXL: [MarketSymbolOption; 1] = [MarketSymbolOption {
    symbol: "SOXL-USDT",
    display: "SOXL/USDT",
}];

/// 底部信息区的标签页。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BottomTab {
    Positions,
    Orders,
    Quotes,
}

/// 右侧交易面板的方向选择（仅本地界面状态）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TradeSide {
    Buy,
    Sell,
}

/// 右侧交易面板的下单类型标签（仅本地界面状态）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TradeOrderType {
    Limit,
    Market,
}

impl TradeOrderType {
    fn label(self) -> &'static str {
        match self {
            Self::Limit => "限价单",
            Self::Market => "市价单",
        }
    }

    fn from_label(label: &str) -> Option<Self> {
        [Self::Limit, Self::Market]
            .into_iter()
            .find(|kind| kind.label() == label)
    }
}

/// 单个 K 线周期的加载状态。
struct KlineState {
    interval: KlineInterval,
    series: Option<ExchangeKlineSeries>,
    error: Option<String>,
}

/// 图表顶部的视图标签：分时图或某个 K 线周期。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChartTab {
    Intraday,
    Kline(KlineInterval),
}

impl ChartTab {
    fn interval(self) -> KlineInterval {
        match self {
            Self::Intraday => KlineInterval::OneMinute,
            Self::Kline(interval) => interval,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Intraday => "分时",
            Self::Kline(interval) => match interval {
                KlineInterval::OneMinute => "1分",
                KlineInterval::FiveMinutes => "5分",
                KlineInterval::FifteenMinutes => "15分",
                KlineInterval::OneHour => "1时",
                KlineInterval::FourHours => "4时",
                KlineInterval::OneDay => "日线",
            },
        }
    }
}

impl KlineState {
    fn new(interval: KlineInterval) -> Self {
        Self {
            interval,
            series: None,
            error: None,
        }
    }

    fn reset(&mut self) {
        self.series = None;
        self.error = None;
    }
}

/// 实时行情条要展示的状态。
///
/// 仅在已连接服务时才有意义：未连接时面板不渲染行情条，避免把“未连接”误读成
/// “一直在加载”。
#[derive(Debug, PartialEq, Eq)]
enum TickerBanner<'a> {
    /// 已发出首次请求，尚未返回。
    Loading,
    /// 最近一次成功的快照；刷新失败时仍保留上次价格。
    Ready(&'a ExchangeTicker),
    /// 尚无成功快照，错误文案统一由页眉通知条展示。
    Failed,
}

/// 把面板当前状态映射为行情条展示内容。
fn ticker_banner<'a>(ticker: Option<&'a ExchangeTicker>, error: Option<&str>) -> TickerBanner<'a> {
    match (ticker, error) {
        (Some(ticker), _) => TickerBanner::Ready(ticker),
        (None, Some(_)) => TickerBanner::Failed,
        (None, None) => TickerBanner::Loading,
    }
}

/// 行情信息栏右侧状态点的三态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TickerBarStatus {
    /// 任一数据源报错。
    Error,
    /// 行情或订单簿尚未就绪，且没有报错。
    Loading,
    /// 行情与订单簿均已就绪且无错误。
    Ready,
}

/// 综合实时行情与订单簿状态推导信息栏状态点。
///
/// 任一数据源存在错误时优先显示异常；仅当行情与订单簿都就绪且无错误时才显示实时，
/// 其余情况统一视为连接中。
fn ticker_bar_status(
    ticker: Option<&ExchangeTicker>,
    ticker_error: Option<&str>,
    order_book: Option<&ExchangeOrderBook>,
    order_book_error: Option<&str>,
) -> TickerBarStatus {
    if ticker_error.is_some() || order_book_error.is_some() {
        return TickerBarStatus::Error;
    }
    let ticker_ready = matches!(ticker_banner(ticker, None), TickerBanner::Ready(_));
    let order_book_ready = order_book_live_state(order_book, None) == OrderBookLiveState::Ready;
    if ticker_ready && order_book_ready {
        TickerBarStatus::Ready
    } else {
        TickerBarStatus::Loading
    }
}

/// 24h 涨跌幅的文案色调。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangeTone {
    Bullish,
    Bearish,
    Neutral,
}

/// 按正/负/零三态格式化 24h 涨跌幅，零值保持中性 `0%`。
fn format_change_percent(change_percent: Decimal) -> (String, ChangeTone) {
    if change_percent > Decimal::ZERO {
        (format!("+{}%", change_percent), ChangeTone::Bullish)
    } else if change_percent < Decimal::ZERO {
        (format!("{}%", change_percent), ChangeTone::Bearish)
    } else {
        ("0%".to_owned(), ChangeTone::Neutral)
    }
}

/// 聚合实时行情、K 线与盘口错误为一条页眉通知文案。
///
/// 相同文案（去除首尾空白后）只保留一次，不同错误按传入顺序用中文分号合并。
fn exchange_alert_message<'a>(errors: impl IntoIterator<Item = Option<&'a str>>) -> Option<String> {
    let mut messages: Vec<&'a str> = Vec::new();
    for error in errors.into_iter().flatten() {
        let error = error.trim();
        if !error.is_empty() && !messages.contains(&error) {
            messages.push(error);
        }
    }
    if messages.is_empty() {
        None
    } else {
        Some(messages.join("；"))
    }
}

/// 当前错误通知是否应当展示：错误非空且未被用户关闭同一文案。
fn visible_exchange_alert<'a>(
    message: Option<&'a str>,
    dismissed: Option<&str>,
) -> Option<&'a str> {
    message.filter(|message| dismissed != Some(*message))
}

#[cfg(test)]
#[derive(Default)]
struct ChartLayoutProbe {
    header_bounds: Option<Bounds<Pixels>>,
    body_bounds: Option<Bounds<Pixels>>,
    period_tabs: Vec<Bounds<Pixels>>,
    symbol_tabs: Vec<Bounds<Pixels>>,
    data_rows: [Vec<Bounds<Pixels>>; 2],
    alert_bounds: Option<Bounds<Pixels>>,
    alert_close_bounds: Option<Bounds<Pixels>>,
    ticker_bar_bounds: Option<Bounds<Pixels>>,
    ticker_bar_children: Vec<Bounds<Pixels>>,
    ticker_stat_font_sizes: Vec<(String, f32)>,
    ticker_latest_price_bounds: Option<Bounds<Pixels>>,
    ticker_latest_price_text: Option<String>,
    root_children: Vec<Bounds<Pixels>>,
    indicator_button_bounds: Option<Bounds<Pixels>>,
    workspace_bounds: Option<Bounds<Pixels>>,
    order_book_bounds: Option<Bounds<Pixels>>,
    order_book_rows: Vec<Bounds<Pixels>>,
    order_book_price_row_bounds: Option<Bounds<Pixels>>,
    order_book_price_text_bounds: Option<Bounds<Pixels>>,
    order_book_spread_bounds: Option<Bounds<Pixels>>,
    order_book_price_font_size: f32,
    order_book_level_font_sizes: Vec<f32>,
    order_book_spread_font_size: f32,
    order_book_price_text: Option<String>,
    order_book_spread_text: Option<String>,
    trade_panel_bounds: Option<Bounds<Pixels>>,
    trade_side_buttons: [Option<Bounds<Pixels>>; 2],
    trade_order_type_trigger: Option<Bounds<Pixels>>,
    trade_order_type_options: Vec<(String, Bounds<Pixels>)>,
    trade_field_labels: Vec<String>,
    trade_info_labels: Vec<String>,
    trade_info_values: Vec<String>,
    trade_percent_buttons: Vec<Bounds<Pixels>>,
    trade_percent_labels: Vec<(String, Bounds<Pixels>)>,
    trade_percent_group_bounds: Option<Bounds<Pixels>>,
    trade_param_dividers: Vec<Bounds<Pixels>>,
    trade_price_bounds: Option<Bounds<Pixels>>,
    trade_quantity_bounds: Option<Bounds<Pixels>>,
    trade_panel_row_children: [Vec<Bounds<Pixels>>; 6],
    trade_panel_row_bounds: [Option<Bounds<Pixels>>; 6],
    bottom_panel_bounds: Option<Bounds<Pixels>>,
}

/// 订单类型下拉选项委托：保持 [`SearchableVec`] 行为，测试构建时记录弹出选项 bounds。
struct TradeOrderTypeOptions {
    items: SearchableVec<&'static str>,
    #[cfg(test)]
    probe: Rc<RefCell<ChartLayoutProbe>>,
}

impl SearchableListDelegate for TradeOrderTypeOptions {
    type Item = &'static str;

    fn items_count(&self, section: usize) -> usize {
        self.items.items_count(section)
    }

    fn item(&self, ix: IndexPath) -> Option<&Self::Item> {
        self.items.item(ix)
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SearchableListItem<Value = V>,
        V: PartialEq,
    {
        self.items.position(value)
    }

    fn perform_search(&mut self, query: &str, window: &mut Window, cx: &mut App) -> Task<()> {
        self.items.perform_search(query, window, cx)
    }

    #[cfg(test)]
    fn render_item(
        &self,
        ix: IndexPath,
        item: &Self::Item,
        checked: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let content = self.items.render_item(ix, item, checked, window, cx);
        content.or_else(|| {
            let probe = self.probe.clone();
            let label = *item;
            Some(
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .child(label)
                    .on_prepaint(move |bounds, _, _| {
                        let mut probe = probe.borrow_mut();
                        if let Some((_, existing)) = probe
                            .trade_order_type_options
                            .iter_mut()
                            .find(|(existing, _)| existing == label)
                        {
                            *existing = bounds;
                        } else {
                            probe
                                .trade_order_type_options
                                .push((label.to_owned(), bounds));
                        }
                    })
                    .into_any_element(),
            )
        })
    }
}

/// 行情报价管理视图。
pub struct MarketPanel {
    exchange: ExchangeMarket,
    market_symbol: &'static str,
    display_symbol: &'static str,
    venue_label: &'static str,
    show_quote_management: bool,
    symbol_options: &'static [MarketSymbolOption],
    symbol: Entity<InputState>,
    name: Entity<InputState>,
    price: Entity<InputState>,
    change_percent: Entity<InputState>,
    /// 已鉴权网关，用于行情报价的增删改查。
    gateway: Option<Arc<dyn MarketGateway>>,
    /// 交易所行情网关；未登录时也可访问公开的实时报价与 K 线代理接口。
    exchange_gateway: Option<Arc<dyn MarketGateway>>,
    table: Entity<TableState<MarketRows>>,
    pagination: PaginationState,
    editing: Option<Uuid>,
    status: PanelStatus,
    /// 最近一次拉取到的交易所实时行情。
    ticker: Option<ExchangeTicker>,
    /// 实时行情拉取失败的本地化提示。
    ticker_error: Option<String>,
    /// 各周期 K 线状态，顺序与 [`KLINE_INTERVALS`] 一致。
    klines: Vec<KlineState>,
    /// 当前图表视图，默认分时。
    chart_tab: ChartTab,
    /// 最新一帧画布布局，用于把鼠标位置映射为 K 线索引。
    chart_plot: Rc<Cell<CandlePlot>>,
    /// 最近一次 prepaint 测得的图表卡片主体实际高度；尚未测量时为 `None`。
    chart_body_height: Rc<Cell<Option<f32>>>,
    /// 运行期测试用于核对 960px 窗口下头部控件与字段的完整可见性。
    #[cfg(test)]
    chart_layout_probe: Rc<RefCell<ChartLayoutProbe>>,
    /// 当前鼠标悬停的 K 线索引（相对当前周期序列）。
    hovered_kline: Option<usize>,
    /// 最近一次拉取到的盘口快照。
    order_book: Option<ExchangeOrderBook>,
    /// 盘口拉取失败提示。
    order_book_error: Option<String>,
    /// 用户已手动关闭的交易所错误通知文案；错误恢复后清空。
    dismissed_alert: Option<String>,
    /// 刷新循环代号；重新连接时递增，使旧循环自然退出。
    ticker_generation: u64,
    /// 是否显示 MACD/RSI 副图，默认只显示主图与成交量。
    show_indicators: bool,
    /// 底部信息区当前标签。
    bottom_tab: BottomTab,
    /// 右侧交易面板当前方向。
    trade_side: TradeSide,
    /// 右侧交易面板当前订单类型。
    trade_order_type: TradeOrderType,
    /// 右侧交易面板订单类型下拉状态。
    trade_order_type_select: Entity<SelectState<TradeOrderTypeOptions>>,
    /// 监听订单类型下拉确认事件。
    _trade_order_type_subscription: Subscription,
    /// 右侧交易面板可编辑价格输入。
    trade_price: Entity<InputState>,
    /// 右侧交易面板可编辑数量输入。
    trade_quantity: Entity<InputState>,
    /// 用户是否手动修改过价格（包括清空输入）；为 true 时行情刷新不得覆盖输入值。
    trade_price_manual: bool,
    /// 最近一次同步到无手动编辑价格输入的默认价，用于仅在行情变化时回填。
    trade_price_last_default: Option<String>,
    /// 监听价格输入变更，用于区分手动编辑与程序同步。
    _trade_price_subscription: Subscription,
    /// 监听数量输入变更，触发订单价值等派生展示刷新。
    _trade_quantity_subscription: Subscription,
    /// 右侧交易面板本地比例选择（仅界面状态）。
    trade_percent: u8,
    /// 底部仓位列表数据。
    positions: Vec<PositionResponse>,
    /// 底部仓位列表加载状态。
    positions_status: PanelStatus,
    /// 底部当前委托列表数据。
    orders: Vec<OrderResponse>,
    /// 底部当前委托列表加载状态。
    orders_status: PanelStatus,
    /// 只读持仓查询网关。
    position_gateway: Option<Arc<dyn PositionGateway>>,
    /// 只读委托查询网关。
    order_gateway: Option<Arc<dyn OrderGateway>>,
    /// 持仓请求代次；连接切换或重新加载时递增，丢弃过期的异步响应。
    positions_generation: u64,
    /// 委托请求代次；连接切换或重新加载时递增，丢弃过期的异步响应。
    orders_generation: u64,
    /// 底部仓位列表滚动句柄，供测试核对末行可访问性。
    #[cfg(test)]
    positions_scroll_handle: ScrollHandle,
    /// 底部当前委托列表滚动句柄，供测试核对末行可访问性。
    #[cfg(test)]
    orders_scroll_handle: ScrollHandle,
}

impl MarketPanel {
    /// 创建现货行情面板及输入框、表格实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_for(
            window,
            cx,
            ExchangeMarket::Binance,
            SPOT_SYMBOLS[0],
            "币安",
            true,
            &SPOT_SYMBOLS,
        )
    }

    /// 创建币安合约（BTC/USDT）行情面板。
    pub fn new_binance_futures(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_for(
            window,
            cx,
            ExchangeMarket::BinanceFutures,
            SINGLE_BTC[0],
            "币安合约",
            false,
            &SINGLE_BTC,
        )
    }

    /// 创建 OKX 美股代币（SOXL/USDT）行情面板。
    pub fn new_okx_stock_token(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_for(
            window,
            cx,
            ExchangeMarket::Okx,
            SINGLE_SOXL[0],
            "OKX",
            false,
            &SINGLE_SOXL,
        )
    }

    fn new_for(
        window: &mut Window,
        cx: &mut Context<Self>,
        exchange: ExchangeMarket,
        symbol_option: MarketSymbolOption,
        venue_label: &'static str,
        show_quote_management: bool,
        symbol_options: &'static [MarketSymbolOption],
    ) -> Self {
        // 默认交易代码为币安 BTC/USDT，新建报价时无需重复输入。
        let symbol = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("代码，如 BTC-USDT")
                .default_value(TICKER_SYMBOL)
        });
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("名称"));
        let price = cx.new(|cx| InputState::new(window, cx).placeholder("最新价"));
        let change_percent = cx.new(|cx| InputState::new(window, cx).placeholder("涨跌幅 %"));
        let trade_price = cx.new(|cx| InputState::new(window, cx).placeholder("价格"));
        let trade_quantity = cx.new(|cx| InputState::new(window, cx).placeholder("0.00"));
        #[cfg(test)]
        let chart_layout_probe = Rc::new(RefCell::new(ChartLayoutProbe::default()));
        #[cfg(test)]
        let option_probe = chart_layout_probe.clone();
        let trade_order_type_select = cx.new(|cx| {
            SelectState::new(
                TradeOrderTypeOptions {
                    items: SearchableVec::new(vec![
                        TradeOrderType::Limit.label(),
                        TradeOrderType::Market.label(),
                    ]),
                    #[cfg(test)]
                    probe: option_probe.clone(),
                },
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let trade_order_type_subscription = cx.subscribe_in(
            &trade_order_type_select,
            window,
            |panel, _select, event: &SelectEvent<TradeOrderTypeOptions>, window, cx| {
                if let SelectEvent::Confirm(Some(label)) = event
                    && let Some(kind) = TradeOrderType::from_label(label)
                {
                    panel.select_trade_order_type(kind, window, cx);
                }
            },
        );
        let trade_price_subscription =
            cx.subscribe(&trade_price, |panel, _input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    // 任何用户改动（包括清空）都视为手动编辑，避免行情刷新回填
                    // 默认价打断“清空重填”；需要恢复默认价时通过方向/订单类型
                    // 切换显式重置。
                    panel.trade_price_manual = true;
                    cx.notify();
                }
            });
        let trade_quantity_subscription =
            cx.subscribe(&trade_quantity, |_panel, _input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
        let owner = cx.weak_entity();
        let table = cx.new(|cx| {
            let delegate = MarketRows {
                rows: Vec::new(),
                owner,
            };
            TableState::new(delegate, window, cx)
        });

        Self {
            exchange,
            market_symbol: symbol_option.symbol,
            display_symbol: symbol_option.display,
            venue_label,
            show_quote_management,
            symbol_options,
            symbol,
            name,
            price,
            change_percent,
            gateway: None,
            exchange_gateway: None,
            table,
            pagination: PaginationState::new(),
            editing: None,
            status: PanelStatus::Disconnected,
            ticker: None,
            ticker_error: None,
            klines: KLINE_INTERVALS.into_iter().map(KlineState::new).collect(),
            chart_tab: ChartTab::Intraday,
            chart_plot: Rc::new(Cell::new(CandlePlot::default())),
            chart_body_height: Rc::new(Cell::new(None)),
            #[cfg(test)]
            chart_layout_probe,
            hovered_kline: None,
            order_book: None,
            order_book_error: None,
            dismissed_alert: None,
            ticker_generation: 0,
            show_indicators: false,
            bottom_tab: BottomTab::Positions,
            trade_side: TradeSide::Buy,
            trade_order_type: TradeOrderType::Limit,
            trade_order_type_select,
            _trade_order_type_subscription: trade_order_type_subscription,
            trade_price,
            trade_quantity,
            trade_price_manual: false,
            trade_price_last_default: None,
            _trade_price_subscription: trade_price_subscription,
            _trade_quantity_subscription: trade_quantity_subscription,
            trade_percent: 0,
            positions: Vec::new(),
            positions_status: PanelStatus::Disconnected,
            orders: Vec::new(),
            orders_status: PanelStatus::Disconnected,
            position_gateway: None,
            order_gateway: None,
            positions_generation: 0,
            orders_generation: 0,
            #[cfg(test)]
            positions_scroll_handle: ScrollHandle::new(),
            #[cfg(test)]
            orders_scroll_handle: ScrollHandle::new(),
        }
    }

    /// 接收根视图建立或清除的已鉴权网关连接。
    pub fn set_gateway(&mut self, gateway: Option<Arc<dyn MarketGateway>>, cx: &mut Context<Self>) {
        self.gateway = gateway.clone();
        self.pagination.reset();
        self.editing = None;
        self.table.update(cx, |table, cx| {
            table.delegate_mut().rows.clear();
            cx.notify();
        });
        self.set_exchange_gateway(gateway, cx);

        if self.gateway.is_some() {
            self.load_page(1, cx);
        } else {
            self.status = PanelStatus::Disconnected;
            cx.notify();
        }
    }

    /// 注入只读持仓与委托查询网关，并清空/加载底部列表。
    pub fn set_trading_gateways(
        &mut self,
        positions: Option<Arc<dyn PositionGateway>>,
        orders: Option<Arc<dyn OrderGateway>>,
        cx: &mut Context<Self>,
    ) {
        self.position_gateway = positions;
        self.order_gateway = orders;
        self.positions_generation = self.positions_generation.wrapping_add(1);
        self.orders_generation = self.orders_generation.wrapping_add(1);
        self.positions.clear();
        self.orders.clear();
        self.positions_status = PanelStatus::Disconnected;
        self.orders_status = PanelStatus::Disconnected;
        if self.position_gateway.is_some() {
            self.load_positions(cx);
        }
        if self.order_gateway.is_some() {
            self.load_orders(cx);
        }
        cx.notify();
    }

    fn load_positions(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.position_gateway.clone() else {
            self.positions_status = PanelStatus::Disconnected;
            cx.notify();
            return;
        };
        self.positions_generation = self.positions_generation.wrapping_add(1);
        let generation = self.positions_generation;
        self.positions_status = PanelStatus::Loading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { fetch_all_positions(gateway.as_ref()) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if !should_apply_listing_response(
                        panel.position_gateway.is_some(),
                        panel.positions_generation,
                        generation,
                    ) {
                        return;
                    }
                    match result {
                        Ok(positions) => {
                            panel.positions = positions;
                            panel.positions_status = PanelStatus::Ready;
                        }
                        Err(error) => {
                            panel.positions_status = PanelStatus::Error(error.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_orders(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.order_gateway.clone() else {
            self.orders_status = PanelStatus::Disconnected;
            cx.notify();
            return;
        };
        self.orders_generation = self.orders_generation.wrapping_add(1);
        let generation = self.orders_generation;
        self.orders_status = PanelStatus::Loading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { fetch_all_pending_orders(gateway.as_ref()) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if !should_apply_listing_response(
                        panel.order_gateway.is_some(),
                        panel.orders_generation,
                        generation,
                    ) {
                        return;
                    }
                    match result {
                        Ok(orders) => {
                            panel.orders = orders;
                            panel.orders_status = PanelStatus::Ready;
                        }
                        Err(error) => {
                            panel.orders_status = PanelStatus::Error(error.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn select_bottom_tab(&mut self, tab: BottomTab, cx: &mut Context<Self>) {
        self.bottom_tab = tab;
        match tab {
            BottomTab::Positions
                if should_auto_load_bottom_list(
                    &self.positions_status,
                    self.position_gateway.is_some(),
                ) =>
            {
                self.load_positions(cx);
            }
            BottomTab::Orders
                if should_auto_load_bottom_list(
                    &self.orders_status,
                    self.order_gateway.is_some(),
                ) =>
            {
                self.load_orders(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// 刷新当前底部标签页对应的列表，供“刷新”按钮和页面切换复用。
    fn refresh_bottom_tab(&mut self, cx: &mut Context<Self>) {
        match self.bottom_tab {
            BottomTab::Positions if self.position_gateway.is_some() => self.load_positions(cx),
            BottomTab::Orders if self.order_gateway.is_some() => self.load_orders(cx),
            BottomTab::Quotes if self.gateway.is_some() => self.load_page(1, cx),
            _ => {}
        }
        cx.notify();
    }

    /// 重新加载持仓与当前委托；服务未连接时保持断开状态。
    pub(crate) fn refresh_trading_lists(&mut self, cx: &mut Context<Self>) {
        if self.position_gateway.is_some() {
            self.load_positions(cx);
        }
        if self.order_gateway.is_some() {
            self.load_orders(cx);
        }
    }

    /// 设置用于公开交易所行情的网关，并重新开始实时行情与 K 线刷新。
    ///
    /// 未登录时根视图会注入不带 Token 的网关，使币安 `BTC/USDT` 行情图
    /// 在页面默认可见。
    pub fn set_exchange_gateway(
        &mut self,
        gateway: Option<Arc<dyn MarketGateway>>,
        cx: &mut Context<Self>,
    ) {
        self.exchange_gateway = gateway;
        // 递增代号后，上一轮实时行情刷新循环会在下一次检查时退出。
        self.ticker_generation = self.ticker_generation.wrapping_add(1);
        let generation = self.ticker_generation;
        self.ticker = None;
        self.ticker_error = None;
        self.hovered_kline = None;
        self.order_book = None;
        self.order_book_error = None;
        self.dismissed_alert = None;
        for kline in &mut self.klines {
            kline.reset();
        }
        self.sync_trade_price_from_market(cx);
        if self.exchange_gateway.is_some() {
            self.start_ticker_refresh(generation, cx);
            self.start_order_book_refresh(generation, cx);
            self.start_intraday_pulse(generation, cx);
        }
        cx.notify();
    }

    /// 切换当前市场交易对并重新开始行情刷新。
    pub fn select_market_symbol(
        &mut self,
        option: MarketSymbolOption,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.market_symbol == option.symbol && self.display_symbol == option.display {
            return;
        }
        self.market_symbol = option.symbol;
        self.display_symbol = option.display;
        // 切换交易对属于上下文切换：清除手动编辑标记并重置默认价追踪，
        // 避免旧交易对手动输入泄漏到新交易对。
        self.trade_price_manual = false;
        self.trade_price_last_default = None;
        let gateway = self.exchange_gateway.clone();
        self.set_exchange_gateway(gateway, cx);
        if self.trade_order_type == TradeOrderType::Limit {
            self.sync_trade_price_to_default(window, cx);
        }
        self.refresh_trading_lists(cx);
    }

    /// 清空悬停索引并刷新视图，供切换市场或面板隐藏时复位头部、数值与十字线。
    pub(crate) fn clear_hover(&mut self, cx: &mut Context<Self>) {
        if self.hovered_kline.take().is_some() {
            cx.notify();
        }
    }

    /// 分时图显示期间持续触发重绘，驱动最新价光点的脉冲动画。
    fn start_intraday_pulse(&mut self, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(INTRADAY_PULSE_INTERVAL)
                    .await;
                let updated = this.update(cx, |panel, cx| {
                    if panel.ticker_generation != generation {
                        return false;
                    }
                    if panel.chart_tab == ChartTab::Intraday {
                        cx.notify();
                    }
                    true
                });
                if !matches!(updated, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// 持续拉取交易所实时行情与默认周期 K 线，直到面板断开连接或被释放。
    fn start_ticker_refresh(&mut self, generation: u64, cx: &mut Context<Self>) {
        let Some(gateway) = self.exchange_gateway.clone() else {
            return;
        };
        let exchange = self.exchange;
        let symbol = self.market_symbol.to_owned();
        cx.spawn(async move |this, cx| {
            loop {
                let gateway = gateway.clone();
                let symbol = symbol.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let ticker = gateway.exchange_ticker(exchange, &symbol);
                        let klines = KLINE_INTERVALS.map(|interval| {
                            (
                                interval,
                                gateway.exchange_klines(exchange, &symbol, interval, KLINE_LIMIT),
                            )
                        });
                        (ticker, klines)
                    })
                    .await;
                let (ticker_result, kline_results) = result;
                let updated = this.update(cx, |panel, cx| {
                    // 连接已变更或断开时结束循环，避免旧任务污染新状态。
                    if panel.ticker_generation != generation {
                        return false;
                    }
                    match ticker_result {
                        Ok(ticker) => {
                            panel.ticker = Some(ticker);
                            panel.ticker_error = None;
                        }
                        Err(error) => panel.ticker_error = Some(error.to_string()),
                    }
                    for (interval, kline_result) in kline_results {
                        if let Some(state) = panel
                            .klines
                            .iter_mut()
                            .find(|state| state.interval == interval)
                        {
                            match kline_result {
                                Ok(series) => {
                                    state.series = Some(series);
                                    state.error = None;
                                }
                                Err(error) => state.error = Some(error.to_string()),
                            }
                        }
                    }
                    let active_len = panel
                        .klines
                        .iter()
                        .find(|state| state.interval == panel.chart_tab.interval())
                        .and_then(|state| state.series.as_ref())
                        .map_or(0, |series| series.items.len());
                    if panel.hovered_kline.is_some_and(|index| index >= active_len) {
                        panel.hovered_kline = None;
                    }
                    panel.sync_trade_price_from_market(cx);
                    panel.reset_dismissed_alert_if_recovered();
                    cx.notify();
                    true
                });
                if !matches!(updated, Ok(true)) {
                    break;
                }
                cx.background_executor()
                    .timer(TICKER_REFRESH_INTERVAL)
                    .await;
            }
        })
        .detach();
    }

    /// 持续拉取盘口快照，刷新频率高于 K 线以贴近实时盘口。
    fn start_order_book_refresh(&mut self, generation: u64, cx: &mut Context<Self>) {
        let Some(gateway) = self.exchange_gateway.clone() else {
            return;
        };
        let exchange = self.exchange;
        let symbol = self.market_symbol.to_owned();
        cx.spawn(async move |this, cx| {
            loop {
                let gateway = gateway.clone();
                let symbol = symbol.clone();
                let result = cx
                    .background_executor()
                    .spawn(
                        async move { gateway.exchange_depth(exchange, &symbol, ORDER_BOOK_LIMIT) },
                    )
                    .await;
                let updated = this.update(cx, |panel, cx| {
                    if panel.ticker_generation != generation {
                        return false;
                    }
                    match result {
                        Ok(book) => {
                            panel.order_book = Some(book);
                            panel.order_book_error = None;
                        }
                        Err(error) => panel.order_book_error = Some(error.to_string()),
                    }
                    panel.sync_trade_price_from_market(cx);
                    panel.reset_dismissed_alert_if_recovered();
                    cx.notify();
                    true
                });
                if !matches!(updated, Ok(true)) {
                    break;
                }
                cx.background_executor()
                    .timer(ORDER_BOOK_REFRESH_INTERVAL)
                    .await;
            }
        })
        .detach();
    }

    /// 聚合当前所有交易所数据错误为一条页眉通知文案。
    fn exchange_alert_message(&self) -> Option<String> {
        exchange_alert_message(
            std::iter::once(self.ticker_error.as_deref())
                .chain(self.klines.iter().map(|state| state.error.as_deref()))
                .chain(std::iter::once(self.order_book_error.as_deref())),
        )
    }

    /// 所有交易所错误恢复后重置通知关闭状态，使后续新失败可再次提醒。
    fn reset_dismissed_alert_if_recovered(&mut self) {
        if self.ticker_error.is_none()
            && self.order_book_error.is_none()
            && self.klines.iter().all(|state| state.error.is_none())
        {
            self.dismissed_alert = None;
        }
    }

    /// 渲染页眉交易所错误通知条：单行截断并可手动关闭。
    fn exchange_alert_banner(&self, message: String, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger_foreground;
        let close_message = message.clone();
        let close_button = div().flex_none().child(
            Button::new("market-exchange-alert-close")
                .ghost()
                .xsmall()
                .label("✕")
                .accessibility_label("关闭错误通知")
                .on_click(
                    cx.listener(move |panel, _: &ClickEvent, _: &mut Window, cx| {
                        panel.dismissed_alert = Some(close_message.clone());
                        cx.notify();
                    }),
                ),
        );
        #[cfg(test)]
        let close_button = {
            let probe = self.chart_layout_probe.clone();
            close_button.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().alert_close_bounds = Some(bounds);
            })
        };
        let banner = h_flex()
            .id("market-exchange-alert")
            .w_full()
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(danger.opacity(0.35))
            .bg(danger.opacity(0.08))
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(danger)
                    .child(message),
            )
            .child(close_button);
        #[cfg(test)]
        let banner = {
            let probe = self.chart_layout_probe.clone();
            banner.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().alert_bounds = Some(bounds);
            })
        };
        banner
    }

    /// 渲染顶部交易所实时行情条。
    ///
    /// 只在有交易所行情网关时渲染（见 [`Self::render`]），因此这里不会出现
    /// “没有行情源却一直提示加载中”的假象。
    fn ticker_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            let mut probe = self.chart_layout_probe.borrow_mut();
            probe.ticker_stat_font_sizes.clear();
            probe.ticker_latest_price_bounds = None;
            probe.ticker_latest_price_text = None;
        }
        #[cfg(test)]
        let stat = {
            let probe = self.chart_layout_probe.clone();
            move |label: &'static str,
                  value: String,
                  value_color: Hsla,
                  label_color: Hsla,
                  value_font_size: f32,
                  slot_width: Option<f32>| {
                market_stat_probed(
                    label,
                    value,
                    value_color,
                    label_color,
                    value_font_size,
                    slot_width,
                    probe.clone(),
                )
            }
        };
        #[cfg(not(test))]
        let stat = |label: &'static str,
                    value: String,
                    value_color: Hsla,
                    label_color: Hsla,
                    value_font_size: f32,
                    slot_width: Option<f32>| {
            market_stat(
                label,
                value,
                value_color,
                label_color,
                value_font_size,
                slot_width,
            )
        };
        let label = format!("{} · {}", self.venue_label, self.display_symbol);
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let foreground = cx.theme().foreground;
        let primary = cx.theme().primary;
        let (live_color, live_label) = match ticker_bar_status(
            self.ticker.as_ref(),
            self.ticker_error.as_deref(),
            self.order_book.as_ref(),
            self.order_book_error.as_deref(),
        ) {
            TickerBarStatus::Error => (cx.theme().danger_foreground, "行情异常"),
            TickerBarStatus::Loading => (muted, "连接中"),
            TickerBarStatus::Ready => (cx.theme().chart_bullish, "实时"),
        };
        let mut bar = h_flex()
            .w_full()
            .items_center()
            .gap_4()
            .px_3()
            .py(px(3.))
            .rounded_md()
            .border_1()
            .border_color(border)
            .bg(cx.theme().muted.opacity(0.45))
            .overflow_hidden()
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(8.)).h(px(8.)).rounded_sm().bg(primary))
                    .child(
                        div()
                            .text_base()
                            .font_bold()
                            .text_color(foreground)
                            .child(label),
                    ),
            );

        match ticker_banner(self.ticker.as_ref(), self.ticker_error.as_deref()) {
            TickerBanner::Ready(ticker) => {
                let (change, change_tone) = format_change_percent(ticker.change_percent);
                let change_color = match change_tone {
                    ChangeTone::Bullish => cx.theme().chart_bullish,
                    ChangeTone::Bearish => cx.theme().chart_bearish,
                    ChangeTone::Neutral => muted,
                };
                let latest_price_value = ticker.price.to_string();
                let latest_price = stat(
                    "最新价",
                    latest_price_value.clone(),
                    foreground,
                    muted,
                    TICKER_LATEST_PRICE_FONT_SIZE,
                    Some(TICKER_LATEST_PRICE_WIDTH),
                );
                #[cfg(test)]
                let latest_price = {
                    let probe = self.chart_layout_probe.clone();
                    probe.borrow_mut().ticker_latest_price_text = Some(latest_price_value.clone());
                    latest_price.on_prepaint(move |bounds, _, _| {
                        probe.borrow_mut().ticker_latest_price_bounds = Some(bounds);
                    })
                };
                bar = bar
                    .child(latest_price)
                    .child(stat(
                        "24h 涨跌",
                        change,
                        change_color,
                        muted,
                        TICKER_OTHER_VALUE_FONT_SIZE,
                        None,
                    ))
                    .child(stat(
                        "更新于",
                        format!("{} UTC", ticker.updated_at.format("%H:%M:%S")),
                        muted,
                        muted,
                        TICKER_OTHER_VALUE_FONT_SIZE,
                        None,
                    ));
            }
            TickerBanner::Failed => {
                // 错误态占位符统一为「—」，并保留「更新于」列，避免与正常态排版跳动。
                let latest_price = stat(
                    "最新价",
                    "—".to_owned(),
                    muted,
                    muted,
                    TICKER_LATEST_PRICE_FONT_SIZE,
                    Some(TICKER_LATEST_PRICE_WIDTH),
                );
                #[cfg(test)]
                let latest_price = {
                    let probe = self.chart_layout_probe.clone();
                    probe.borrow_mut().ticker_latest_price_text = Some("—".to_owned());
                    latest_price.on_prepaint(move |bounds, _, _| {
                        probe.borrow_mut().ticker_latest_price_bounds = Some(bounds);
                    })
                };
                bar = bar
                    .child(latest_price)
                    .child(stat(
                        "24h 涨跌",
                        "—".to_owned(),
                        muted,
                        muted,
                        TICKER_OTHER_VALUE_FONT_SIZE,
                        None,
                    ))
                    .child(stat(
                        "更新于",
                        "—".to_owned(),
                        muted,
                        muted,
                        TICKER_OTHER_VALUE_FONT_SIZE,
                        None,
                    ));
            }
            TickerBanner::Loading => {
                bar = bar.child(stat(
                    "状态",
                    "正在获取实时行情...".to_owned(),
                    muted,
                    muted,
                    TICKER_OTHER_VALUE_FONT_SIZE,
                    None,
                ));
            }
        }

        let bar = bar.child(div().flex_1()).child(
            h_flex()
                .flex_none()
                .items_center()
                .gap_1()
                .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(live_color))
                .child(div().text_xs().text_color(muted).child(live_label)),
        );
        #[cfg(test)]
        let bar = {
            let probe = self.chart_layout_probe.clone();
            bar.on_children_prepainted(move |bounds, _, _| {
                probe.borrow_mut().ticker_bar_children = bounds.to_vec();
            })
        };
        let bar = div()
            .id("market-ticker-bar")
            .w_full()
            .flex_none()
            .child(bar);
        #[cfg(test)]
        let bar = {
            let probe = self.chart_layout_probe.clone();
            bar.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().ticker_bar_bounds = Some(bounds);
            })
        };
        bar
    }

    /// 渲染行情 K 线图：七个视图共用同一套头部、固定布局与绘制规则。
    fn kline_chart(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_interval = self.chart_tab.interval();
        let is_intraday = matches!(self.chart_tab, ChartTab::Intraday);
        let compact_toolbar =
            window.viewport_size().width.as_f32() < COMPACT_TOOLBAR_MAX_VIEWPORT_WIDTH;
        let state = self
            .klines
            .iter()
            .find(|state| state.interval == active_interval);

        let mut tabs = h_flex()
            .gap(px(if compact_toolbar { 2.0 } else { 4.0 }))
            .items_center();
        let tab_options = [
            ChartTab::Intraday,
            ChartTab::Kline(KlineInterval::OneMinute),
            ChartTab::Kline(KlineInterval::FiveMinutes),
            ChartTab::Kline(KlineInterval::FifteenMinutes),
            ChartTab::Kline(KlineInterval::OneHour),
            ChartTab::Kline(KlineInterval::FourHours),
            ChartTab::Kline(KlineInterval::OneDay),
        ];
        for (index, tab) in tab_options.into_iter().enumerate() {
            let selected = tab == self.chart_tab;
            let mut button = Button::new(("kline-tab", index))
                .xsmall()
                .label(tab.label());
            button = if selected {
                button.primary()
            } else {
                button.ghost()
            };
            tabs = tabs.child(button.on_click(cx.listener(
                move |panel, _: &ClickEvent, _: &mut Window, cx| {
                    panel.chart_tab = tab;
                    panel.hovered_kline = None;
                    cx.notify();
                },
            )));
        }
        #[cfg(test)]
        let tabs = {
            let probe = self.chart_layout_probe.clone();
            tabs.on_children_prepainted(move |bounds, _, _| {
                probe.borrow_mut().period_tabs = bounds.to_vec();
            })
        };

        let mut symbol_tabs = h_flex().gap_1().items_center().flex_none();
        if self.symbol_options.len() > 1 {
            for (index, option) in self.symbol_options.iter().copied().enumerate() {
                let active = self.market_symbol == option.symbol;
                let label = if compact_toolbar {
                    option.display.split('/').next().unwrap_or(option.display)
                } else {
                    option.display
                };
                let mut button = Button::new(("market-symbol", index)).xsmall().label(label);
                button = if active {
                    button.primary()
                } else {
                    button.ghost()
                };
                symbol_tabs = symbol_tabs.child(button.on_click(cx.listener(
                    move |panel, _: &ClickEvent, window: &mut Window, cx| {
                        panel.select_market_symbol(option, window, cx);
                    },
                )));
            }
        }
        #[cfg(test)]
        let symbol_tabs = {
            let probe = self.chart_layout_probe.clone();
            symbol_tabs.on_children_prepainted(move |bounds, _, _| {
                probe.borrow_mut().symbol_tabs = bounds.to_vec();
            })
        };
        let mut indicator_button = Button::new("toggle-indicators").xsmall().label("指标");
        indicator_button = if self.show_indicators {
            indicator_button.primary()
        } else {
            indicator_button.ghost()
        };
        let indicator_button =
            indicator_button.on_click(cx.listener(|panel, _: &ClickEvent, _: &mut Window, cx| {
                panel.show_indicators = !panel.show_indicators;
                cx.notify();
            }));
        #[cfg(test)]
        let indicator_button = {
            let probe = self.chart_layout_probe.clone();
            div()
                .child(indicator_button)
                .on_prepaint(move |bounds, _, _| {
                    probe.borrow_mut().indicator_button_bounds = Some(bounds);
                })
        };
        let right_tools = h_flex()
            .gap_1()
            .items_center()
            .child(tabs)
            .child(indicator_button);

        let mut top_row = h_flex()
            .w_full()
            .h(px(HEADER_TOP_ROW_HEIGHT))
            .flex_none()
            .gap(px(if compact_toolbar { 4.0 } else { 8.0 }))
            .items_center()
            .justify_between()
            .overflow_hidden();
        if self.symbol_options.len() > 1 {
            top_row = top_row.child(symbol_tabs).child(right_tools);
        } else {
            let venue_symbol_label = if compact_toolbar {
                self.display_symbol.to_owned()
            } else {
                format!("{} · {}", self.venue_label, self.display_symbol)
            };
            top_row = top_row
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .child(venue_symbol_label),
                )
                .child(right_tools);
        }

        let series = state.and_then(|state| state.series.as_ref());
        let state_error = state.and_then(|state| state.error.as_deref());
        let data_state = chart_data_state(series, state_error);
        let ready = series
            .filter(|series| !series.items.is_empty())
            .map(|series| {
                let items = Rc::new(series.items.clone());
                let derived = Rc::new(ChartDerivedData::from_items_for_view(&items, is_intraday));
                (items, derived)
            });
        let header_model = ready.as_ref().and_then(|(items, derived)| {
            ChartHeaderModel::from_items_with_points(
                is_intraday,
                active_interval,
                items,
                &derived.intraday,
                self.hovered_kline,
            )
        });

        let mut first_data_row = h_flex()
            .w_full()
            .h(px(DATA_ROW_HEIGHT))
            .flex_none()
            .gap_2()
            .items_center()
            .min_w_0()
            .text_xs();
        let mut second_data_row = h_flex()
            .w_full()
            .h(px(DATA_ROW_HEIGHT))
            .flex_none()
            .gap_2()
            .items_center()
            .min_w_0()
            .text_xs();
        if let Some(model) = &header_model {
            first_data_row = first_data_row.child(
                div()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground)
                    .child(model.time_label.clone()),
            );
            for (index, field) in model.fields.iter().enumerate() {
                let field = kline_stat_field(field, cx);
                if index < 3 {
                    first_data_row = first_data_row.child(field);
                } else {
                    second_data_row = second_data_row.child(field);
                }
            }
        }
        #[cfg(test)]
        let (first_data_row, second_data_row) = {
            let first_probe = self.chart_layout_probe.clone();
            let second_probe = self.chart_layout_probe.clone();
            (
                first_data_row.on_children_prepainted(move |bounds, _, _| {
                    first_probe.borrow_mut().data_rows[0] = bounds.to_vec();
                }),
                second_data_row.on_children_prepainted(move |bounds, _, _| {
                    second_probe.borrow_mut().data_rows[1] = bounds.to_vec();
                }),
            )
        };
        let data_row = v_flex()
            .w_full()
            .h(px(DATA_ROW_HEIGHT * 2.0))
            .flex_none()
            .gap_0()
            .overflow_hidden()
            .child(first_data_row)
            .child(second_data_row);

        let status_slot = div()
            .w_full()
            .h(px(STATUS_SLOT_HEIGHT))
            .flex_none()
            .overflow_hidden();

        let header = v_flex()
            .w_full()
            .h(px(HEADER_HEIGHT))
            .flex_none()
            .gap_1()
            .overflow_hidden()
            .child(top_row)
            .child(data_row)
            .child(status_slot);

        let measured_body_height = self.chart_body_height.get();
        let layout = measured_body_height
            .and_then(|height| chart_layout_with_indicators(height, self.show_indicators));
        let body: AnyElement = match (data_state, series, ready, layout) {
            (ChartDataState::Ready, Some(_), Some((items, derived)), Some(layout)) => {
                let hover_index = self.hovered_kline.filter(|index| *index < items.len());
                let selected_index = hover_index.unwrap_or(items.len() - 1);
                let volume_text = format_display_volume(items[selected_index].volume);
                let indicator = derived.indicator_texts(selected_index);
                let baseline = items.first().map(|kline| kline_price(kline.open));
                let mapping_mode = if is_intraday {
                    ChartMappingMode::Even
                } else {
                    ChartMappingMode::Slot
                };
                let plot_slot = self.chart_plot.clone();
                let mut grid = cx.theme().muted_foreground;
                grid.a = 0.22;
                let mut crosshair = cx.theme().muted_foreground;
                crosshair.a = 0.45;
                let axis_color = cx.theme().muted_foreground;
                let border = cx.theme().border;
                let tokens = crate::ui::theme::current_palette();
                let palette = CandlePalette {
                    bullish: cx.theme().chart_bullish,
                    bearish: cx.theme().chart_bearish,
                    grid,
                    crosshair,
                    dif: rgb(tokens.macd_dif).into(),
                    dea: rgb(tokens.macd_dea).into(),
                    rsi: rgb(tokens.rsi).into(),
                    axis: axis_color,
                };
                let histogram_color = if indicator.histogram >= 0.0 {
                    palette.bullish
                } else {
                    palette.bearish
                };

                let main_items = items.clone();
                let main_points = derived.clone();
                let main_canvas = canvas(
                    move |bounds, _, _| {
                        plot_slot.set(CandlePlot::from_bounds(&bounds));
                    },
                    move |bounds, (), window, cx| {
                        if is_intraday {
                            paint_intraday(
                                &bounds,
                                main_items.as_slice(),
                                main_points.intraday.as_slice(),
                                baseline,
                                active_interval,
                                palette,
                                hover_index,
                                window,
                                cx,
                            );
                        } else {
                            paint_candles(
                                &bounds,
                                main_items.as_slice(),
                                active_interval,
                                palette,
                                hover_index,
                                window,
                                cx,
                            );
                        }
                    },
                )
                .size_full();

                let axis_items = items.clone();
                let axis_canvas = canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        paint_time_axis(
                            &bounds,
                            axis_items.as_slice(),
                            active_interval,
                            mapping_mode,
                            axis_color,
                            window,
                            cx,
                        );
                    },
                )
                .size_full();

                let volume_items = items.clone();
                let volume_points = derived.clone();
                let volume_canvas = canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        if is_intraday {
                            paint_intraday_volume(
                                &bounds,
                                volume_items.as_slice(),
                                volume_points.intraday.as_slice(),
                                active_interval,
                                palette,
                                hover_index,
                                window,
                            );
                        } else {
                            paint_volume(
                                &bounds,
                                volume_items.as_slice(),
                                active_interval,
                                palette,
                                hover_index,
                                window,
                            );
                        }
                    },
                )
                .size_full();

                let macd_items = items.clone();
                let macd_derived = derived.clone();
                let macd_canvas = canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        paint_macd(
                            &bounds,
                            macd_items.as_slice(),
                            &macd_derived.macd,
                            active_interval,
                            mapping_mode,
                            palette,
                            hover_index,
                            window,
                        );
                    },
                )
                .size_full();

                let rsi_items = items.clone();
                let rsi_derived = derived.clone();
                let rsi_canvas = canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        paint_rsi(
                            &bounds,
                            rsi_items.as_slice(),
                            &rsi_derived.rsi,
                            active_interval,
                            mapping_mode,
                            palette,
                            hover_index,
                            window,
                        );
                    },
                )
                .size_full();

                let mut chart = v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_0()
                    .on_mouse_move(cx.listener(|panel, event: &MouseMoveEvent, _window, cx| {
                        let intraday = panel.chart_tab == ChartTab::Intraday;
                        let total = panel
                            .klines
                            .iter()
                            .find(|state| state.interval == panel.chart_tab.interval())
                            .and_then(|state| state.series.as_ref())
                            .map_or(0, |series| series.items.len());
                        let plot = panel.chart_plot.get();
                        let index = if intraday {
                            plot.hover_index_even(event.position.x.as_f32(), total)
                        } else {
                            plot.hover_index(event.position.x.as_f32(), total)
                        };
                        if panel.hovered_kline != index {
                            panel.hovered_kline = index;
                            cx.notify();
                        }
                    }))
                    .on_mouse_exit(cx.listener(|panel, _: &MouseExitEvent, _window, cx| {
                        if panel.hovered_kline.take().is_some() {
                            cx.notify();
                        }
                    }))
                    .child(
                        v_flex()
                            .flex_auto()
                            .h(px(layout.main_height + layout.time_axis_height))
                            .min_h_0()
                            .w_full()
                            .gap_0()
                            .overflow_hidden()
                            .child(div().flex_1().min_h_0().w_full().child(main_canvas))
                            .child(
                                div()
                                    .h(px(layout.time_axis_height))
                                    .w_full()
                                    .flex_none()
                                    .overflow_hidden()
                                    .child(axis_canvas),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .h(px(layout.volume_section_height))
                            .flex_none()
                            .gap_0()
                            .pt_1()
                            .border_t_1()
                            .border_color(border)
                            .overflow_hidden()
                            .child(
                                h_flex()
                                    .w_full()
                                    .h(px(SECTION_TITLE_HEIGHT))
                                    .flex_none()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .text_color(axis_color)
                                    .child("成交量")
                                    .child(volume_text),
                            )
                            .child(div().flex_1().min_h_0().w_full().child(volume_canvas)),
                    );
                if layout.macd_section_height > 0.0 {
                    chart = chart.child(
                        v_flex()
                            .w_full()
                            .h(px(layout.macd_section_height))
                            .flex_none()
                            .gap_0()
                            .pt_1()
                            .border_t_1()
                            .border_color(border)
                            .overflow_hidden()
                            .child(
                                h_flex()
                                    .w_full()
                                    .h(px(SECTION_TITLE_HEIGHT))
                                    .flex_none()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .child(div().text_color(axis_color).child("MACD(12,26,9)"))
                                    .child(
                                        div()
                                            .text_color(palette.dif)
                                            .child(format!("DIF {}", indicator.dif)),
                                    )
                                    .child(
                                        div()
                                            .text_color(palette.dea)
                                            .child(format!("DEA {}", indicator.dea)),
                                    )
                                    .child(
                                        div()
                                            .text_color(histogram_color)
                                            .child(format!("MACD {}", indicator.macd)),
                                    ),
                            )
                            .child(div().flex_1().min_h_0().w_full().child(macd_canvas)),
                    );
                }
                if layout.rsi_section_height > 0.0 {
                    chart = chart.child(
                        v_flex()
                            .w_full()
                            .h(px(layout.rsi_section_height))
                            .flex_none()
                            .gap_0()
                            .pt_1()
                            .border_t_1()
                            .border_color(border)
                            .overflow_hidden()
                            .child(
                                h_flex()
                                    .w_full()
                                    .h(px(SECTION_TITLE_HEIGHT))
                                    .flex_none()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .child(div().text_color(axis_color).child("RSI(14)"))
                                    .child(
                                        div()
                                            .text_color(palette.rsi)
                                            .child(format!("RSI {}", indicator.rsi)),
                                    ),
                            )
                            .child(div().flex_1().min_h_0().w_full().child(rsi_canvas)),
                    );
                }
                chart.into_any_element()
            }
            (ChartDataState::Ready, Some(_), _, None) if measured_body_height.is_none() => {
                placeholder_text(
                    "正在计算图表布局...".to_owned(),
                    cx.theme().muted_foreground,
                )
            }
            (ChartDataState::Ready, Some(_), _, None) => placeholder_text(
                "窗口高度不足，无法显示图表".to_owned(),
                cx.theme().danger_foreground,
            ),
            (ChartDataState::Empty | ChartDataState::Failed, ..) => {
                placeholder_text("暂无行情数据".to_owned(), cx.theme().muted_foreground)
            }
            (ChartDataState::Loading, ..) | (_, None, _, _) => {
                placeholder_text("正在获取行情图...".to_owned(), cx.theme().muted_foreground)
            }
            (_, _, _, _) => {
                placeholder_text("正在获取行情图...".to_owned(), cx.theme().muted_foreground)
            }
        };

        let measured_body_height = self.chart_body_height.clone();
        #[cfg(test)]
        let measured_layout_probe = self.chart_layout_probe.clone();
        let panel = cx.weak_entity();
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(px(CHART_CARD_GAP))
            .p(px(CHART_CARD_PADDING))
            .border(px(CHART_CARD_BORDER))
            .border_color(cx.theme().border)
            .bg(cx.theme().muted.opacity(0.35))
            .rounded_md()
            .overflow_hidden()
            .child(header)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .overflow_hidden()
                    .child(body),
            )
            .on_children_prepainted(move |bounds, _window, app| {
                let Some(body_bounds) = bounds.last() else {
                    return;
                };
                let height = body_bounds.size.height.as_f32();
                if !height.is_finite() {
                    return;
                }
                let height = height.max(0.0);
                #[cfg(test)]
                {
                    let mut probe = measured_layout_probe.borrow_mut();
                    probe.header_bounds = bounds.first().copied();
                    probe.body_bounds = Some(*body_bounds);
                }
                if measured_body_height
                    .get()
                    .is_none_or(|previous| (height - previous).abs() > 0.5)
                {
                    measured_body_height.set(Some(height));
                    let _ = panel.update(app, |_, cx| cx.notify());
                }
            })
    }

    /// 行情工作区：左侧 K 线大图与右侧订单簿等高并排，占总内容区约一半高度。
    fn market_workspace(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        height: f32,
    ) -> impl IntoElement {
        let _ = window;
        let row = h_flex()
            .w_full()
            .h(px(height))
            .min_h_0()
            .gap_3()
            .child(self.kline_chart(window, cx))
            .child(self.order_book_panel(cx, height));
        #[cfg(test)]
        let row = {
            let probe = self.chart_layout_probe.clone();
            row.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().workspace_bounds = Some(bounds);
            })
        };
        row
    }

    /// 渲染盘口卡片：卖盘在上、最新价居中、买盘在下；档位数随工作区高度自适应。
    fn order_book_panel(&self, cx: &mut Context<Self>, workspace_height: f32) -> impl IntoElement {
        let capacity_levels = order_book_visible_levels(workspace_height);
        let visible_levels = capacity_levels;
        // 标题档位数必须与买卖两侧实际渲染行数一致，避免文案与实际列表矛盾。
        let rendered_levels = match &self.order_book {
            Some(book) => (
                capacity_levels.min(book.bids.len()),
                capacity_levels.min(book.asks.len()),
            ),
            None => (0, 0),
        };
        #[cfg(test)]
        {
            let mut probe = self.chart_layout_probe.borrow_mut();
            probe.order_book_rows.clear();
            probe.order_book_price_row_bounds = None;
            probe.order_book_price_text_bounds = None;
            probe.order_book_spread_bounds = None;
            probe.order_book_price_font_size = 0.0;
            probe.order_book_level_font_sizes.clear();
            probe.order_book_spread_font_size = 0.0;
            probe.order_book_price_text = None;
            probe.order_book_spread_text = None;
        }
        let live_color =
            match order_book_live_state(self.order_book.as_ref(), self.order_book_error.as_deref())
            {
                OrderBookLiveState::Error => cx.theme().danger_foreground,
                OrderBookLiveState::Loading => cx.theme().muted_foreground,
                OrderBookLiveState::Ready => cx.theme().chart_bullish,
            };
        let mut card = v_flex()
            .w(px(ORDER_BOOK_WIDTH))
            .h_full()
            .gap_2()
            .p_2()
            .border_1()
            .rounded_md()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted.opacity(0.45))
            .overflow_hidden()
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .px_1()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(live_color))
                            .child(div().text_sm().font_bold().child("订单簿")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(if self.order_book.is_some() {
                                format!("买 {} / 卖 {} 档", rendered_levels.0, rendered_levels.1)
                            } else {
                                "买/卖 — 档".to_owned()
                            }),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .px_1()
                    .pb_1()
                    .gap_1()
                    .border_b_1()
                    .border_color(cx.theme().border.opacity(0.7))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(div().flex_1().min_w_0().child("价格"))
                    .child(div().flex_1().min_w_0().text_right().child("数量"))
                    .child(div().flex_1().min_w_0().text_right().child("累计")),
            );
        let Some(book) = &self.order_book else {
            let (message, color) = match &self.order_book_error {
                Some(_) => ("暂无盘口数据".to_owned(), cx.theme().muted_foreground),
                None => ("正在获取盘口...".to_owned(), cx.theme().muted_foreground),
            };
            card = card.child(placeholder_text(message.clone(), color));
            #[cfg(test)]
            let card = {
                let probe = self.chart_layout_probe.clone();
                card.on_prepaint(move |bounds, _, _| {
                    probe.borrow_mut().order_book_bounds = Some(bounds);
                })
            };
            return card
                .id("order-book-card")
                .role(gpui_kit::Role::Group)
                .aria_label("订单簿")
                .aria_value(message)
                .observed_ui();
        };

        let ask_color = cx.theme().chart_bearish;
        let bid_color = cx.theme().chart_bullish;
        let muted = cx.theme().muted_foreground;

        let ask_count = book.asks.len().min(visible_levels);
        let bid_count = book.bids.len().min(visible_levels);
        let ask_depths = cumulative_depths(&book.asks[..ask_count]);
        let bid_depths = cumulative_depths(&book.bids[..bid_count]);
        let max_depth = ask_depths
            .last()
            .copied()
            .unwrap_or_default()
            .max(bid_depths.last().copied().unwrap_or_default());

        let mut asks = v_flex().w_full().flex_none().gap_0();
        for index in (0..ask_count).rev() {
            let ratio = depth_ratio(ask_depths[index], max_depth);
            let row = {
                #[cfg(test)]
                {
                    order_book_row_probed(
                        &book.asks[index],
                        ask_color,
                        muted,
                        ask_color,
                        ratio,
                        ask_depths[index],
                        self.chart_layout_probe.clone(),
                    )
                }
                #[cfg(not(test))]
                {
                    order_book_row(
                        &book.asks[index],
                        ask_color,
                        muted,
                        ask_color,
                        ratio,
                        ask_depths[index],
                    )
                }
            };
            #[cfg(test)]
            let row = {
                let probe = self.chart_layout_probe.clone();
                row.on_prepaint(move |bounds, _, _| {
                    probe.borrow_mut().order_book_rows.push(bounds);
                })
            };
            asks = asks.child(row);
        }
        let mut bids = v_flex().w_full().flex_none().gap_0();
        for index in 0..bid_count {
            let ratio = depth_ratio(bid_depths[index], max_depth);
            let row = {
                #[cfg(test)]
                {
                    order_book_row_probed(
                        &book.bids[index],
                        bid_color,
                        muted,
                        bid_color,
                        ratio,
                        bid_depths[index],
                        self.chart_layout_probe.clone(),
                    )
                }
                #[cfg(not(test))]
                {
                    order_book_row(
                        &book.bids[index],
                        bid_color,
                        muted,
                        bid_color,
                        ratio,
                        bid_depths[index],
                    )
                }
            };
            #[cfg(test)]
            let row = {
                let probe = self.chart_layout_probe.clone();
                row.on_prepaint(move |bounds, _, _| {
                    probe.borrow_mut().order_book_rows.push(bounds);
                })
            };
            bids = bids.child(row);
        }

        let (price_text, price_color) = match &self.ticker {
            Some(ticker) => {
                let color = if ticker.change_percent.is_sign_negative() {
                    ask_color
                } else {
                    bid_color
                };
                (ticker.price.to_string(), color)
            }
            None => ("--".to_owned(), muted),
        };
        let spread = match (book.bids.first(), book.asks.first()) {
            (Some(bid), Some(ask)) => {
                format!("价差 {}", (ask.price - bid.price).normalize())
            }
            _ => String::new(),
        };

        #[cfg(test)]
        {
            let mut probe = self.chart_layout_probe.borrow_mut();
            probe.order_book_price_text = Some(price_text.clone());
            probe.order_book_spread_text = Some(spread.clone());
        }
        let price_text = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .line_height(relative(1.0))
            .text_size(px(ORDER_BOOK_PRICE_FONT_SIZE))
            .text_color(price_color)
            .child(price_text);
        #[cfg(test)]
        let price_text = {
            let probe = self.chart_layout_probe.clone();
            price_text.on_prepaint(move |bounds, window, _| {
                let font_size = window
                    .text_style()
                    .font_size
                    .to_pixels(window.rem_size())
                    .as_f32();
                let mut probe = probe.borrow_mut();
                probe.order_book_price_text_bounds = Some(bounds);
                probe.order_book_price_font_size = font_size;
            })
        };
        let spread = div()
            .flex_none()
            .min_w_0()
            .max_w(px(88.))
            .truncate()
            .line_height(relative(1.0))
            .text_size(px(ORDER_BOOK_SPREAD_FONT_SIZE))
            .text_color(muted)
            .child(spread);
        #[cfg(test)]
        let spread = {
            let probe = self.chart_layout_probe.clone();
            spread.on_prepaint(move |bounds, window, _| {
                let font_size = window
                    .text_style()
                    .font_size
                    .to_pixels(window.rem_size())
                    .as_f32();
                let mut probe = probe.borrow_mut();
                probe.order_book_spread_bounds = Some(bounds);
                probe.order_book_spread_font_size = font_size;
            })
        };
        let price_row = h_flex()
            .h(px(ORDER_BOOK_PRICE_ROW_HEIGHT))
            .w_full()
            .flex_none()
            .px_2()
            .gap_2()
            .items_center()
            .justify_between()
            .overflow_hidden()
            .rounded_sm()
            .border_1()
            .border_color(price_color.opacity(0.2))
            .bg(price_color.opacity(0.09))
            .child(price_text)
            .child(spread);
        #[cfg(test)]
        let price_row = {
            let probe = self.chart_layout_probe.clone();
            price_row.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().order_book_price_row_bounds = Some(bounds);
            })
        };
        card = card.child(asks).child(price_row).child(bids);
        #[cfg(test)]
        let card = {
            let probe = self.chart_layout_probe.clone();
            card.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().order_book_bounds = Some(bounds);
            })
        };
        let book_summary = if self.order_book.is_some() {
            format!("买 {} / 卖 {} 档", rendered_levels.0, rendered_levels.1)
        } else {
            "暂无盘口数据".to_owned()
        };
        // 订单簿卡片进入可访问元素树，参与越界/重叠机检。
        card.id("order-book-card")
            .role(gpui_kit::Role::Group)
            .aria_label("订单簿")
            .aria_value(book_summary)
            .observed_ui()
    }

    /// 将价格输入重置为当前方向的默认价（买一/卖一/最新价/空），并清除手动编辑标记。
    fn sync_trade_price_to_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.trade_price_manual = false;
        let desired = default_trade_price(
            self.trade_side,
            self.order_book.as_ref(),
            self.ticker.as_ref(),
        )
        .map(|price| price.to_string());
        self.trade_price_last_default = desired.clone();
        self.trade_price.update(cx, |state, cx| {
            state.set_value(desired.unwrap_or_default(), window, cx);
        });
        cx.notify();
    }

    /// 行情/订单簿更新后同步默认价：仅在限价单且未手动编辑时跟随最新默认价。
    ///
    /// 手动编辑（含清空输入）后保留用户输入，直到通过方向/订单类型切换或切换交易对显式重置。
    fn sync_trade_price_from_market(&mut self, cx: &mut Context<Self>) {
        if self.trade_order_type != TradeOrderType::Limit {
            return;
        }
        let desired = default_trade_price(
            self.trade_side,
            self.order_book.as_ref(),
            self.ticker.as_ref(),
        )
        .map(|price| price.to_string());
        if self.trade_price_manual {
            self.trade_price_last_default = desired;
            return;
        }
        let next_value = desired.clone().unwrap_or_default();
        if self.trade_price.read(cx).value().as_ref() == next_value {
            self.trade_price_last_default = desired;
            return;
        }
        let entity_id = cx.entity_id();
        let trade_price = self.trade_price.clone();
        let applied = cx
            .with_window(entity_id, move |window, cx| {
                trade_price.update(cx, |state, cx| state.set_value(next_value, window, cx));
            })
            .is_some();
        if applied {
            self.trade_price_last_default = desired;
        }
    }

    /// 切换交易方向：仅更新本地状态并同步默认价，不调用任何下单接口。
    fn select_trade_side(&mut self, side: TradeSide, window: &mut Window, cx: &mut Context<Self>) {
        self.trade_side = side;
        if self.trade_order_type == TradeOrderType::Limit {
            self.sync_trade_price_to_default(window, cx);
        } else {
            self.trade_price_manual = false;
            cx.notify();
        }
    }

    /// 切换订单类型：市价单禁用价格输入并显示“市价”，限价单恢复当前方向默认价。
    fn select_trade_order_type(
        &mut self,
        kind: TradeOrderType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trade_order_type = kind;
        match kind {
            TradeOrderType::Limit => self.sync_trade_price_to_default(window, cx),
            TradeOrderType::Market => {
                self.trade_price_manual = false;
                self.trade_price
                    .update(cx, |state, cx| state.set_value("市价", window, cx));
                cx.notify();
            }
        }
    }

    /// 图表下方交易面板：带标签的参数行 + 双大买入/卖出按钮 + 信息行（仅界面展示，不提交委托）。
    fn trade_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            let mut probe = self.chart_layout_probe.borrow_mut();
            probe.trade_param_dividers.clear();
            probe.trade_percent_labels.clear();
            probe.trade_percent_group_bounds = None;
        }
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let foreground = cx.theme().foreground;
        // 行情异常或尚未就绪时禁用比例与买卖按钮，避免误以为可以下单。
        let market_status = ticker_bar_status(
            self.ticker.as_ref(),
            self.ticker_error.as_deref(),
            self.order_book.as_ref(),
            self.order_book_error.as_deref(),
        );
        let trading_enabled = matches!(market_status, TickerBarStatus::Ready);
        let trading_hint = match market_status {
            TickerBarStatus::Error => "行情异常，暂不可下单",
            TickerBarStatus::Loading => "行情加载中，暂不可下单",
            TickerBarStatus::Ready => "",
        };
        let is_market = self.trade_order_type == TradeOrderType::Market;
        let base_asset = self
            .display_symbol
            .split('/')
            .next()
            .unwrap_or(self.display_symbol);
        let price_text = self.trade_price.read(cx).value().to_string();
        let quantity_text = self.trade_quantity.read(cx).value().to_string();
        let order_price = trade_order_price(
            self.trade_order_type,
            self.trade_side,
            &price_text,
            self.order_book.as_ref(),
            self.ticker.as_ref(),
        );
        let order_value = trade_order_value_text(
            self.trade_order_type,
            self.trade_side,
            &price_text,
            &quantity_text,
            self.order_book.as_ref(),
            self.ticker.as_ref(),
        );
        let estimated_fee = trade_estimated_fee_text(
            self.trade_order_type,
            self.trade_side,
            &price_text,
            &quantity_text,
            self.order_book.as_ref(),
            self.ticker.as_ref(),
        );
        // 暂无真实账户余额数据源：界面显示占位，后续接入后可直接复用
        // `trade_max_buy_quantity` 计算可买数量。
        let available_balance: Option<Decimal> = None;
        let available_balance_text = match available_balance {
            Some(balance) => format!("{balance:.2} USDT"),
            None => "-- USDT".to_owned(),
        };
        let max_buy_quantity_text = match trade_max_buy_quantity(available_balance, order_price) {
            Some(quantity) => format!("{} {base_asset}", compact_decimal(quantity, 8)),
            None => format!("-- {base_asset}"),
        };
        let current_position = current_position_text(
            &self.positions_status,
            &self.positions,
            self.market_symbol,
            base_asset,
        );
        #[cfg(test)]
        {
            let mut probe = self.chart_layout_probe.borrow_mut();
            probe.trade_order_type_options.clear();
            probe.trade_field_labels = vec![
                "类型".to_owned(),
                "价格 (USDT)".to_owned(),
                format!("数量 ({base_asset})"),
                "比例".to_owned(),
            ];
            probe.trade_info_labels = vec![
                "可用余额".to_owned(),
                "可买数量".to_owned(),
                "预估手续费".to_owned(),
                "当前仓位".to_owned(),
                "订单价值".to_owned(),
            ];
            probe.trade_info_values = vec![
                available_balance_text.clone(),
                max_buy_quantity_text.clone(),
                estimated_fee.clone(),
                current_position.clone(),
                order_value.clone(),
            ];
        }

        let label_style = |text: String| {
            div()
                .flex_none()
                .w(px(TRADE_PARAM_LABEL_WIDTH))
                .text_xs()
                .line_height(relative(1.0))
                .text_color(muted)
                .child(text)
        };

        let order_type_control = div().flex_1().min_w_0().child(
            Select::new(&self.trade_order_type_select)
                .small()
                .w_full()
                .accessibility_label("订单类型"),
        );
        #[cfg(test)]
        let order_type_control = {
            let probe = self.chart_layout_probe.clone();
            order_type_control.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().trade_order_type_trigger = Some(bounds);
            })
        };

        let price_control = div().flex_1().min_w_0().child(
            Input::new(&self.trade_price)
                .small()
                .w_full()
                .aria_label("价格 (USDT)")
                .disabled(is_market),
        );
        #[cfg(test)]
        let price_control = {
            let probe = self.chart_layout_probe.clone();
            price_control.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().trade_price_bounds = Some(bounds);
            })
        };

        let quantity_control = div().flex_1().min_w_0().child(
            Input::new(&self.trade_quantity)
                .small()
                .w_full()
                .aria_label(format!("数量 ({base_asset})")),
        );
        #[cfg(test)]
        let quantity_control = {
            let probe = self.chart_layout_probe.clone();
            quantity_control.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().trade_quantity_bounds = Some(bounds);
            })
        };

        let mut percent_controls = h_flex()
            .flex_none()
            .items_center()
            .gap(px(TRADE_PERCENT_GAP));
        for (index, percent) in [0_u8, 25, 50, 75, 100].into_iter().enumerate() {
            let active = self.trade_percent == percent;
            let percent_label = format!("{percent}%");
            let mut button = Button::new(("trade-percent", index))
                .xsmall()
                .accessibility_label(percent_label.clone())
                .flex_none()
                .w(px(TRADE_PERCENT_BUTTON_WIDTH));
            let label = div()
                .min_w_0()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(percent_label.clone());
            #[cfg(test)]
            let label = {
                let probe = self.chart_layout_probe.clone();
                label.on_prepaint(move |bounds, _, _| {
                    probe
                        .borrow_mut()
                        .trade_percent_labels
                        .push((percent_label.clone(), bounds));
                })
            };
            button = button.child(label);
            button = if active {
                button.primary()
            } else {
                button.ghost()
            };
            button = button.disabled(!trading_enabled);
            percent_controls = percent_controls.child(button.on_click(cx.listener(
                move |panel, _: &ClickEvent, _: &mut Window, cx| {
                    panel.trade_percent = percent;
                    cx.notify();
                },
            )));
        }
        #[cfg(test)]
        let percent_controls = {
            let probe = self.chart_layout_probe.clone();
            percent_controls.on_children_prepainted(move |bounds, _, _| {
                probe.borrow_mut().trade_percent_buttons = bounds.to_vec();
            })
        };
        let percent_group = div().flex_none().child(percent_controls);
        #[cfg(test)]
        let percent_group = {
            let probe = self.chart_layout_probe.clone();
            percent_group.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().trade_percent_group_bounds = Some(bounds);
            })
        };

        let param_row0 = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .overflow_hidden()
            .child(label_style("类型".to_owned()))
            .child(order_type_control);
        #[cfg(test)]
        let param_row0 = {
            let children_probe = self.chart_layout_probe.clone();
            let bounds_probe = self.chart_layout_probe.clone();
            let row = param_row0.on_children_prepainted(move |bounds, _, _| {
                children_probe.borrow_mut().trade_panel_row_children[0] = bounds.to_vec();
            });
            div()
                .w_full()
                .on_prepaint(move |bounds, _, _| {
                    bounds_probe.borrow_mut().trade_panel_row_bounds[0] = Some(bounds);
                })
                .child(row)
        };

        let param_row1 = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .overflow_hidden()
            .child(label_style("价格 (USDT)".to_owned()))
            .child(price_control);
        #[cfg(test)]
        let param_row1 = {
            let children_probe = self.chart_layout_probe.clone();
            let bounds_probe = self.chart_layout_probe.clone();
            let row = param_row1.on_children_prepainted(move |bounds, _, _| {
                children_probe.borrow_mut().trade_panel_row_children[1] = bounds.to_vec();
            });
            div()
                .w_full()
                .on_prepaint(move |bounds, _, _| {
                    bounds_probe.borrow_mut().trade_panel_row_bounds[1] = Some(bounds);
                })
                .child(row)
        };

        let param_row2 = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .overflow_hidden()
            .child(label_style(format!("数量 ({base_asset})")))
            .child(quantity_control);
        #[cfg(test)]
        let param_row2 = {
            let children_probe = self.chart_layout_probe.clone();
            let bounds_probe = self.chart_layout_probe.clone();
            let row = param_row2.on_children_prepainted(move |bounds, _, _| {
                children_probe.borrow_mut().trade_panel_row_children[2] = bounds.to_vec();
            });
            div()
                .w_full()
                .on_prepaint(move |bounds, _, _| {
                    bounds_probe.borrow_mut().trade_panel_row_bounds[2] = Some(bounds);
                })
                .child(row)
        };

        let param_row3 = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .overflow_hidden()
            .child(label_style("比例".to_owned()))
            .child(percent_group);
        #[cfg(test)]
        let param_row3 = {
            let children_probe = self.chart_layout_probe.clone();
            let bounds_probe = self.chart_layout_probe.clone();
            let row = param_row3.on_children_prepainted(move |bounds, _, _| {
                children_probe.borrow_mut().trade_panel_row_children[3] = bounds.to_vec();
            });
            div()
                .w_full()
                .on_prepaint(move |bounds, _, _| {
                    bounds_probe.borrow_mut().trade_panel_row_bounds[3] = Some(bounds);
                })
                .child(row)
        };

        let param_divider = || {
            let divider = div()
                .w_full()
                .h(px(TRADE_PARAM_DIVIDER_HEIGHT))
                .flex_none()
                .bg(border);
            #[cfg(test)]
            let divider = {
                let probe = self.chart_layout_probe.clone();
                divider.on_prepaint(move |bounds, _, _| {
                    probe.borrow_mut().trade_param_dividers.push(bounds);
                })
            };
            divider
        };

        let param_group = v_flex()
            .w_full()
            .flex_none()
            .gap(px(TRADE_PARAM_GROUP_GAP))
            .child(param_row0)
            .child(param_divider())
            .child(param_row1)
            .child(param_divider())
            .child(param_row2)
            .child(param_divider())
            .child(param_row3);

        let buy_button = Button::new("trade-side-buy")
            .success()
            .label("买入")
            .h(px(36.))
            .w_full()
            .disabled(!trading_enabled)
            .on_click(
                cx.listener(|panel, _: &ClickEvent, window: &mut Window, cx| {
                    panel.select_trade_side(TradeSide::Buy, window, cx);
                }),
            );
        let sell_button = Button::new("trade-side-sell")
            .danger()
            .label("卖出")
            .h(px(36.))
            .w_full()
            .disabled(!trading_enabled)
            .on_click(
                cx.listener(|panel, _: &ClickEvent, window: &mut Window, cx| {
                    panel.select_trade_side(TradeSide::Sell, window, cx);
                }),
            );
        let buy_slot = div().flex_1().min_w_0().child(buy_button);
        #[cfg(test)]
        let buy_slot = {
            let probe = self.chart_layout_probe.clone();
            buy_slot.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().trade_side_buttons[0] = Some(bounds);
            })
        };
        let sell_slot = div().flex_1().min_w_0().child(sell_button);
        #[cfg(test)]
        let sell_slot = {
            let probe = self.chart_layout_probe.clone();
            sell_slot.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().trade_side_buttons[1] = Some(bounds);
            })
        };
        let row_buttons = h_flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap_2()
            .child(buy_slot)
            .child(sell_slot);
        #[cfg(test)]
        let row_buttons = {
            let children_probe = self.chart_layout_probe.clone();
            let bounds_probe = self.chart_layout_probe.clone();
            let row = row_buttons.on_children_prepainted(move |bounds, _, _| {
                children_probe.borrow_mut().trade_panel_row_children[4] = bounds.to_vec();
            });
            div()
                .w_full()
                .on_prepaint(move |bounds, _, _| {
                    bounds_probe.borrow_mut().trade_panel_row_bounds[4] = Some(bounds);
                })
                .child(row)
        };

        let row_info = h_flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(14.))
            .text_xs()
            .line_height(relative(1.0))
            .text_color(muted)
            .overflow_hidden()
            .child(trade_info_inline(
                "可用余额",
                available_balance_text,
                muted,
                foreground,
            ))
            .child(trade_info_inline(
                "可买数量",
                max_buy_quantity_text,
                muted,
                foreground,
            ))
            .child(trade_info_inline(
                "预估手续费",
                estimated_fee,
                muted,
                foreground,
            ))
            .child(trade_info_inline(
                "当前仓位",
                current_position,
                muted,
                foreground,
            ))
            .child(trade_info_inline(
                "订单价值",
                order_value,
                muted,
                foreground,
            ))
            .child(trade_check_row("只减仓", border))
            .child(trade_check_row("止盈/止损", border));
        // 行情未就绪/异常时，信息行改为单行提示，避免在 960 宽度下与占位数值挤在一起被截断。
        let row_info = if trading_enabled {
            row_info
        } else {
            h_flex()
                .w_full()
                .flex_none()
                .items_center()
                .gap_2()
                .h(px(14.))
                .text_xs()
                .line_height(relative(1.0))
                .text_color(cx.theme().danger_foreground)
                .child(trading_hint.to_owned())
        };
        #[cfg(test)]
        let row_info = {
            let children_probe = self.chart_layout_probe.clone();
            let bounds_probe = self.chart_layout_probe.clone();
            let row = row_info.on_children_prepainted(move |bounds, _, _| {
                children_probe.borrow_mut().trade_panel_row_children[5] = bounds.to_vec();
            });
            div()
                .w_full()
                .on_prepaint(move |bounds, _, _| {
                    bounds_probe.borrow_mut().trade_panel_row_bounds[5] = Some(bounds);
                })
                .child(row)
        };

        let card = v_flex()
            .w_full()
            // 宽屏下限制下单表单最大内容宽度，避免输入框与买卖按钮被无限拉宽。
            .max_w(px(TRADE_PANEL_MAX_WIDTH))
            .flex_none()
            .h(px(TRADE_PANEL_HEIGHT))
            .justify_center()
            .px_3()
            .py(px(TRADE_PANEL_PADDING_Y))
            .gap(px(TRADE_PANEL_GAP))
            .rounded_md()
            .border_1()
            .border_color(border)
            .bg(cx.theme().muted.opacity(0.45))
            .overflow_hidden()
            .child(param_group)
            .child(row_buttons)
            .child(row_info);
        #[cfg(test)]
        let card = {
            let probe = self.chart_layout_probe.clone();
            card.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().trade_panel_bounds = Some(bounds);
            })
        };
        let panel_summary = if trading_enabled {
            "可下单".to_owned()
        } else {
            trading_hint.to_owned()
        };
        // 下单面板进入可访问元素树，参与越界/重叠/网格机检。
        card.id("trade-panel")
            .role(gpui_kit::Role::Group)
            .aria_label("下单面板")
            .aria_value(panel_summary)
            .observed_ui()
    }

    /// 底部多标签信息区：仓位 / 当前委托 / 行情报价（仅现货）。
    fn market_bottom_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger_foreground;
        let foreground = cx.theme().foreground;
        let connected = self.gateway.is_some();
        let is_quote_error = self.status.is_error();

        let mut tabs = h_flex().items_center().gap_2();
        let mut tab_options = vec![
            (BottomTab::Positions, "仓位"),
            (BottomTab::Orders, "当前委托"),
        ];
        if self.show_quote_management {
            tab_options.push((BottomTab::Quotes, "行情报价"));
        }
        for (index, (tab, label)) in tab_options.into_iter().enumerate() {
            let active = self.bottom_tab == tab;
            let mut button = Button::new(("market-bottom-tab", index))
                .small()
                .label(label);
            button = if active {
                button.primary()
            } else {
                button.ghost()
            };
            tabs = tabs.child(button.on_click(cx.listener(
                move |panel, _: &ClickEvent, _: &mut Window, cx| {
                    panel.select_bottom_tab(tab, cx);
                },
            )));
        }

        let (status_text, status_error) = match self.bottom_tab {
            BottomTab::Positions => (
                self.positions_status.text(),
                self.positions_status.is_error(),
            ),
            BottomTab::Orders => (self.orders_status.text(), self.orders_status.is_error()),
            BottomTab::Quotes => (self.status.text(), is_quote_error),
        };
        let refresh_button = Button::new("market-bottom-refresh")
            .small()
            .label("刷新")
            .on_click(cx.listener(|panel, _: &ClickEvent, _: &mut Window, cx| {
                panel.refresh_bottom_tab(cx);
            }));
        let status_label = status_text.clone();
        let tab_bar = h_flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap_2()
            .child(tabs)
            .child(div().flex_1())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(if status_error { danger } else { muted })
                    .child(status_text),
            )
            .child(refresh_button);

        let content: AnyElement = match self.bottom_tab {
            BottomTab::Positions => {
                let body: AnyElement = match &self.positions_status {
                    PanelStatus::Disconnected => {
                        placeholder_text("连接服务后查看仓位".to_owned(), muted)
                    }
                    PanelStatus::Loading => placeholder_text("正在加载仓位...".to_owned(), muted),
                    PanelStatus::Error(error) => placeholder_text(error.clone(), danger),
                    PanelStatus::Ready if self.positions.is_empty() => {
                        placeholder_text("暂无仓位".to_owned(), muted)
                    }
                    PanelStatus::Ready => {
                        let mut list = v_flex()
                            .id("market-bottom-positions-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scroll();
                        #[cfg(test)]
                        {
                            list = list.track_scroll(&self.positions_scroll_handle);
                        }
                        for position in &self.positions {
                            let direction = position_direction(position.quantity);
                            let direction_color = match position.quantity.signum() {
                                1 => cx.theme().chart_bullish,
                                -1 => cx.theme().chart_bearish,
                                _ => muted,
                            };
                            let (pnl_text, pnl_color) = match position.unrealized_pnl {
                                Some(pnl) if pnl > Decimal::ZERO => (
                                    format!("+{}", compact_number(pnl)),
                                    cx.theme().chart_bullish,
                                ),
                                Some(pnl) if pnl < Decimal::ZERO => {
                                    (compact_number(pnl), cx.theme().chart_bearish)
                                }
                                Some(pnl) => (compact_number(pnl), muted),
                                None => ("--".to_owned(), muted),
                            };
                            let market_price = position
                                .market_price
                                .map_or_else(|| "--".to_owned(), compact_number);
                            let market_value = position
                                .market_value
                                .map_or_else(|| "--".to_owned(), compact_number);
                            list = list.child(
                                h_flex()
                                    .w_full()
                                    .flex_none()
                                    .h(px(24.))
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .border_b_1()
                                    .border_color(border.opacity(0.5))
                                    .text_xs()
                                    .child(bottom_cell(position.symbol.clone(), foreground))
                                    .child(bottom_cell(direction, direction_color))
                                    .child(bottom_cell(position.quantity.to_string(), foreground))
                                    .child(bottom_cell(
                                        compact_number(position.avg_cost),
                                        foreground,
                                    ))
                                    .child(bottom_cell(market_price, foreground))
                                    .child(bottom_cell(pnl_text, pnl_color))
                                    .child(bottom_cell(market_value, foreground)),
                            );
                        }
                        list.into_any_element()
                    }
                };
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(bottom_table_header(
                        &[
                            "市场",
                            "方向",
                            "数量",
                            "开仓价",
                            "当前价",
                            "未实现盈亏",
                            "市值",
                        ],
                        border,
                        muted,
                    ))
                    .child(body)
                    .into_any_element()
            }
            BottomTab::Orders => {
                let body: AnyElement = match &self.orders_status {
                    PanelStatus::Disconnected => {
                        placeholder_text("连接服务后查看当前委托".to_owned(), muted)
                    }
                    PanelStatus::Loading => {
                        placeholder_text("正在加载当前委托...".to_owned(), muted)
                    }
                    PanelStatus::Error(error) => placeholder_text(error.clone(), danger),
                    PanelStatus::Ready if self.orders.is_empty() => {
                        placeholder_text("暂无当前委托".to_owned(), muted)
                    }
                    PanelStatus::Ready => {
                        let mut list = v_flex()
                            .id("market-bottom-orders-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scroll();
                        #[cfg(test)]
                        {
                            list = list.track_scroll(&self.orders_scroll_handle);
                        }
                        for order in &self.orders {
                            let side_color = match order.side {
                                OrderSide::Buy => cx.theme().chart_bullish,
                                OrderSide::Sell => cx.theme().chart_bearish,
                            };
                            list = list.child(
                                h_flex()
                                    .w_full()
                                    .flex_none()
                                    .h(px(24.))
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .border_b_1()
                                    .border_color(border.opacity(0.5))
                                    .text_xs()
                                    .child(bottom_cell(
                                        order.created_at.format("%m-%d %H:%M").to_string(),
                                        foreground,
                                    ))
                                    .child(bottom_cell(order.symbol.clone(), foreground))
                                    .child(bottom_cell(order_side_label(order.side), side_color))
                                    .child(bottom_cell(compact_number(order.price), foreground))
                                    .child(bottom_cell(order.quantity.to_string(), foreground))
                                    .child(bottom_cell(order_status_label(order.status), muted)),
                            );
                        }
                        list.into_any_element()
                    }
                };
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(bottom_table_header(
                        &["时间", "市场", "方向", "价格", "数量", "状态"],
                        border,
                        muted,
                    ))
                    .child(body)
                    .into_any_element()
            }
            BottomTab::Quotes => v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap_2()
                .p_2()
                .child(self.form_bar(cx))
                .child(if connected {
                    paginated_table(&self.table, self.pagination_bar(cx), border).into_any_element()
                } else {
                    placeholder_text("请先连接服务".to_owned(), muted)
                })
                .child(
                    div()
                        .flex_none()
                        .text_sm()
                        .text_color(if is_quote_error { danger } else { muted })
                        .child(self.status.text()),
                )
                .into_any_element(),
        };

        let panel = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_2()
            .child(tab_bar)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .bg(cx.theme().muted.opacity(0.35))
                    .overflow_hidden()
                    .child(content),
            );
        #[cfg(test)]
        let panel = {
            let probe = self.chart_layout_probe.clone();
            panel.on_prepaint(move |bounds, _, _| {
                probe.borrow_mut().bottom_panel_bounds = Some(bounds);
            })
        };
        // 底部信息区进入可访问元素树，参与越界/重叠/网格机检。
        panel
            .id("market-bottom-panel")
            .role(gpui_kit::Role::Group)
            .aria_label("底部信息区")
            .aria_value(status_label)
            .observed_ui()
    }

    fn load_page(&mut self, page: u32, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        self.status = PanelStatus::Loading;
        self.pagination.set_page(page);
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
                            panel.pagination.set_total(quote_page.total);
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
                            panel.load_page(panel.pagination.page(), cx);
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
                    Ok(_) => panel.load_page(panel.pagination.page(), cx),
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
                    Ok(()) => panel.load_page(panel.pagination.page(), cx),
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
            .w_full()
            .items_center()
            .gap_2()
            .px_2()
            .py(px(4.))
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted.opacity(0.3))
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
        let pagination = self.pagination;
        pagination_controls(
            "market",
            pagination.page(),
            pagination.total(),
            PAGE_SIZE,
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                if let Some(page) = this.pagination.prev_page() {
                    this.load_page(page, cx);
                }
            }),
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                if let Some(page) = this.pagination.next_page(PAGE_SIZE) {
                    this.load_page(page, cx);
                }
            }),
        )
    }
}

/// 按交易方向取默认价格：买入取买一、卖出取卖一，缺订单簿时回退最新价。
fn default_trade_price(
    side: TradeSide,
    order_book: Option<&ExchangeOrderBook>,
    ticker: Option<&ExchangeTicker>,
) -> Option<Decimal> {
    let book_price = order_book.and_then(|book| match side {
        TradeSide::Buy => book.bids.first().map(|level| level.price),
        TradeSide::Sell => book.asks.first().map(|level| level.price),
    });
    book_price.or_else(|| ticker.map(|ticker| ticker.price))
}

/// 解析交易面板里的正数输入；空值、非法文本与非正数均视为无效。
fn parse_trade_decimal(value: &str) -> Option<Decimal> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    Decimal::from_str(trimmed)
        .ok()
        .filter(|value| *value > Decimal::ZERO)
}

/// 解析订单价格：限价单取输入，市价单取方向默认价/最新价。
fn trade_order_price(
    order_type: TradeOrderType,
    side: TradeSide,
    price_text: &str,
    order_book: Option<&ExchangeOrderBook>,
    ticker: Option<&ExchangeTicker>,
) -> Option<Decimal> {
    match order_type {
        TradeOrderType::Limit => parse_trade_decimal(price_text),
        TradeOrderType::Market => {
            default_trade_price(side, order_book, ticker).filter(|price| *price > Decimal::ZERO)
        }
    }
}

/// 计算并格式化交易面板“订单价值”：合法价格 × 数量显示两位小数，否则占位 0.00。
fn trade_order_value_text(
    order_type: TradeOrderType,
    side: TradeSide,
    price_text: &str,
    quantity_text: &str,
    order_book: Option<&ExchangeOrderBook>,
    ticker: Option<&ExchangeTicker>,
) -> String {
    let price = trade_order_price(order_type, side, price_text, order_book, ticker);
    let quantity = parse_trade_decimal(quantity_text);
    match (price, quantity) {
        (Some(price), Some(quantity)) => match price.checked_mul(quantity) {
            Some(value) => format!("{value:.2} USDT"),
            None => "0.00 USDT".to_owned(),
        },
        _ => "0.00 USDT".to_owned(),
    }
}

/// 预估手续费：价格 × 数量 × 0.1%，保留两位小数；无效输入或溢出返回 0.00 USDT。
fn trade_estimated_fee_text(
    order_type: TradeOrderType,
    side: TradeSide,
    price_text: &str,
    quantity_text: &str,
    order_book: Option<&ExchangeOrderBook>,
    ticker: Option<&ExchangeTicker>,
) -> String {
    let fee_rate = Decimal::new(1, 3);
    let price = trade_order_price(order_type, side, price_text, order_book, ticker);
    let quantity = parse_trade_decimal(quantity_text);
    let fee = price
        .zip(quantity)
        .and_then(|(price, quantity)| price.checked_mul(quantity))
        .and_then(|value| value.checked_mul(fee_rate));
    fee.map_or_else(|| "0.00 USDT".to_owned(), |fee| format!("{fee:.2} USDT"))
}

/// 可买数量：可用余额与有效正价格时返回 `available / price`，否则为 `None`。
fn trade_max_buy_quantity(available: Option<Decimal>, price: Option<Decimal>) -> Option<Decimal> {
    let available = available.filter(|value| *value > Decimal::ZERO)?;
    let price = price.filter(|value| *value > Decimal::ZERO)?;
    available.checked_div(price)
}

fn trade_info_inline(
    label: &'static str,
    value: String,
    muted: Hsla,
    foreground: Hsla,
) -> impl IntoElement {
    h_flex()
        .flex_none()
        .items_center()
        .gap_1()
        .child(div().flex_none().text_color(muted).child(label))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(foreground)
                .child(value),
        )
}

fn trade_check_row(label: &'static str, border: Hsla) -> impl IntoElement {
    h_flex()
        .flex_none()
        .items_center()
        .gap_1()
        .child(
            div()
                .w(px(10.))
                .h(px(10.))
                .rounded_sm()
                .border_1()
                .border_color(border),
        )
        .child(div().child(label))
}

fn bottom_table_header(labels: &[&'static str], border: Hsla, muted: Hsla) -> impl IntoElement {
    let mut row = h_flex()
        .w_full()
        .flex_none()
        .h(px(22.))
        .items_center()
        .gap_2()
        .px_2()
        .border_b_1()
        .border_color(border)
        .text_xs()
        .text_color(muted);
    for label in labels {
        row = row.child(div().flex_1().min_w_0().truncate().child(*label));
    }
    row
}

fn bottom_cell(value: impl Into<SharedString>, color: Hsla) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_color(color)
        .child(value.into())
}

fn order_side_label(side: OrderSide) -> &'static str {
    match side {
        OrderSide::Buy => "买入",
        OrderSide::Sell => "卖出",
    }
}

fn order_status_label(status: OrderStatus) -> &'static str {
    match status {
        OrderStatus::Pending => "待成交",
        OrderStatus::Filled => "已成交",
        OrderStatus::Cancelled => "已撤单",
    }
}

fn position_direction(quantity: i64) -> &'static str {
    if quantity > 0 {
        "多"
    } else if quantity < 0 {
        "空"
    } else {
        "平"
    }
}

#[cfg(not(test))]
fn order_book_row(
    level: &ExchangeOrderBookLevel,
    price_color: Hsla,
    quantity_color: Hsla,
    depth_color: Hsla,
    depth_ratio: f32,
    cumulative: Decimal,
) -> gpui_kit::Div {
    order_book_row_with_text_decorator(
        level,
        price_color,
        quantity_color,
        depth_color,
        depth_ratio,
        cumulative,
        |text| text,
    )
}

/// 测试构建：与 [`order_book_row`] 使用同一渲染实现，并在实际档位文本 prepaint 时
/// 从窗口解析后的文本样式读取字号。
#[cfg(test)]
fn order_book_row_probed(
    level: &ExchangeOrderBookLevel,
    price_color: Hsla,
    quantity_color: Hsla,
    depth_color: Hsla,
    depth_ratio: f32,
    cumulative: Decimal,
    probe: Rc<RefCell<ChartLayoutProbe>>,
) -> gpui_kit::Div {
    order_book_row_with_text_decorator(
        level,
        price_color,
        quantity_color,
        depth_color,
        depth_ratio,
        cumulative,
        move |text| {
            let probe = probe.clone();
            text.on_prepaint(move |_, window, _| {
                let font_size = window
                    .text_style()
                    .font_size
                    .to_pixels(window.rem_size())
                    .as_f32();
                probe
                    .borrow_mut()
                    .order_book_level_font_sizes
                    .push(font_size);
            })
        },
    )
}

fn order_book_row_with_text_decorator(
    level: &ExchangeOrderBookLevel,
    price_color: Hsla,
    quantity_color: Hsla,
    depth_color: Hsla,
    depth_ratio: f32,
    cumulative: Decimal,
    decorate_text: impl Fn(gpui_kit::Div) -> gpui_kit::Div,
) -> gpui_kit::Div {
    h_flex()
        .relative()
        .flex_none()
        .h(px(ORDER_BOOK_ROW_HEIGHT))
        .w_full()
        .px_1()
        .gap_1()
        .items_center()
        .overflow_hidden()
        .rounded_sm()
        .child(
            div()
                .absolute()
                .top(px(1.))
                .bottom(px(1.))
                .right(px(0.))
                .w(relative(depth_ratio))
                .rounded_sm()
                .bg(depth_color.opacity(0.12)),
        )
        .child(decorate_text(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(ORDER_BOOK_LEVEL_FONT_SIZE))
                .text_color(price_color)
                .child(compact_number(level.price)),
        ))
        .child(decorate_text(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .text_size(px(ORDER_BOOK_LEVEL_FONT_SIZE))
                .text_color(quantity_color)
                .child(compact_quantity(level.quantity)),
        ))
        .child(decorate_text(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .text_size(px(ORDER_BOOK_LEVEL_FONT_SIZE))
                .text_color(quantity_color)
                .child(compact_quantity(cumulative)),
        ))
}

fn cumulative_depths(levels: &[ExchangeOrderBookLevel]) -> Vec<Decimal> {
    let mut total = Decimal::ZERO;
    levels
        .iter()
        .map(|level| {
            total += level.quantity.max(Decimal::ZERO);
            total
        })
        .collect()
}

/// 校验异步列表响应是否仍属于当前会话与最新一次请求。
fn should_apply_listing_response(
    gateway_present: bool,
    current_generation: u64,
    expected_generation: u64,
) -> bool {
    gateway_present && current_generation == expected_generation
}

/// 仅当列表处于未连接或错误状态时，切换标签才自动触发一次加载。
fn should_auto_load_bottom_list(status: &PanelStatus, gateway_present: bool) -> bool {
    gateway_present && matches!(status, PanelStatus::Disconnected | PanelStatus::Error(_))
}

/// 依次拉取全部持仓页，避免当前交易对落在首屏之外时被误判为 0。
fn fetch_all_positions(
    gateway: &dyn PositionGateway,
) -> Result<Vec<PositionResponse>, GatewayError> {
    let mut items = Vec::new();
    let mut page = 1_u32;
    loop {
        let page_result = gateway.list_positions(page, BOTTOM_LIST_PAGE_SIZE, None)?;
        let page_len = page_result.items.len();
        items.extend(page_result.items);
        if page_len == 0 || i64::try_from(items.len()).unwrap_or(i64::MAX) >= page_result.total {
            break;
        }
        page = page.saturating_add(1);
    }
    Ok(items)
}

/// 依次拉取全部待成交委托页，使“当前委托”展示完整。
fn fetch_all_pending_orders(
    gateway: &dyn OrderGateway,
) -> Result<Vec<OrderResponse>, GatewayError> {
    let mut items = Vec::new();
    let mut page = 1_u32;
    loop {
        let page_result =
            gateway.list_orders(page, BOTTOM_LIST_PAGE_SIZE, Some(OrderStatus::Pending))?;
        let page_len = page_result.items.len();
        items.extend(page_result.items);
        if page_len == 0 || i64::try_from(items.len()).unwrap_or(i64::MAX) >= page_result.total {
            break;
        }
        page = page.saturating_add(1);
    }
    Ok(items)
}

/// 计算交易面板“当前仓位”展示文案：仅在持仓列表就绪后才允许显示 0。
fn current_position_text(
    status: &PanelStatus,
    positions: &[PositionResponse],
    market_symbol: &str,
    base_asset: &str,
) -> String {
    match status {
        PanelStatus::Ready => positions
            .iter()
            .find(|position| position.symbol == market_symbol)
            .map_or_else(
                || format!("0.00 {base_asset}"),
                |position| format!("{} {base_asset}", position.quantity),
            ),
        PanelStatus::Loading => "加载中".to_owned(),
        PanelStatus::Disconnected | PanelStatus::Error(_) => "--".to_owned(),
    }
}

/// 盘口状态指示灯的三种状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrderBookLiveState {
    /// 请求失败（包括首次加载失败与刷新失败）。
    Error,
    /// 尚未拿到首个快照或切换交易对后的加载阶段。
    Loading,
    /// 已有可用快照。
    Ready,
}

fn order_book_live_state(
    book: Option<&ExchangeOrderBook>,
    error: Option<&str>,
) -> OrderBookLiveState {
    if error.is_some() {
        OrderBookLiveState::Error
    } else if book.is_none() {
        OrderBookLiveState::Loading
    } else {
        OrderBookLiveState::Ready
    }
}

fn depth_ratio(value: Decimal, max: Decimal) -> f32 {
    let Some(value) = value.to_f32() else {
        return 0.0;
    };
    let Some(max) = max.to_f32() else {
        return 0.0;
    };
    if value <= 0.0 || max <= f32::EPSILON || !max.is_finite() {
        0.0
    } else {
        (value / max).clamp(0.05, 1.0)
    }
}

fn kline_stat_field(field: &HeaderField, cx: &App) -> impl IntoElement {
    let value_color = match field.tone {
        HeaderTone::Default => None,
        HeaderTone::Bullish => Some(cx.theme().chart_bullish),
        HeaderTone::Bearish => Some(cx.theme().chart_bearish),
    };
    let mut value = div().child(field.value.clone());
    if let Some(color) = value_color {
        value = value.text_color(color);
    }
    h_flex()
        .gap_1()
        .items_center()
        .flex_none()
        .child(
            div()
                .text_color(cx.theme().muted_foreground)
                .child(field.label),
        )
        .child(value)
        // 图表头部数据字段进入可访问元素树，参与机检。
        .id(gpui_kit::ElementId::Name(
            format!("kline-field-{}", field.label).into(),
        ))
        .role(gpui_kit::Role::Label)
        .aria_label(field.label)
        .aria_value(field.value.clone())
        .observed_ui()
}

fn compact_number(value: Decimal) -> String {
    compact_decimal(value, 4)
}

/// 数量与累计量合约最多支持 8 位小数，不能沿用 4 位小数的展示精度。
fn compact_quantity(value: Decimal) -> String {
    compact_decimal(value, 8)
}

fn compact_decimal(value: Decimal, scale: usize) -> String {
    let text = format!("{value:.scale$}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(not(test))]
fn market_stat(
    label: &'static str,
    value: String,
    value_color: Hsla,
    label_color: Hsla,
    value_font_size: f32,
    slot_width: Option<f32>,
) -> gpui_kit::Div {
    market_stat_with_value_decorator(
        label,
        value,
        value_color,
        label_color,
        value_font_size,
        slot_width,
        |value| value,
    )
}

/// 测试构建：与 [`market_stat`] 使用同一渲染实现，并在实际数值文本 prepaint 时
/// 从窗口解析后的文本样式读取字号，避免 probe 直接镜像被测常量。
#[cfg(test)]
fn market_stat_probed(
    label: &'static str,
    value: String,
    value_color: Hsla,
    label_color: Hsla,
    value_font_size: f32,
    slot_width: Option<f32>,
    probe: Rc<RefCell<ChartLayoutProbe>>,
) -> gpui_kit::Div {
    market_stat_with_value_decorator(
        label,
        value,
        value_color,
        label_color,
        value_font_size,
        slot_width,
        move |value| {
            value.on_prepaint(move |_, window, _| {
                let font_size = window
                    .text_style()
                    .font_size
                    .to_pixels(window.rem_size())
                    .as_f32();
                probe
                    .borrow_mut()
                    .ticker_stat_font_sizes
                    .push((label.to_owned(), font_size));
            })
        },
    )
}

fn market_stat_with_value_decorator(
    label: &'static str,
    value: String,
    value_color: Hsla,
    label_color: Hsla,
    value_font_size: f32,
    slot_width: Option<f32>,
    decorate_value: impl FnOnce(gpui_kit::Div) -> gpui_kit::Div,
) -> gpui_kit::Div {
    let mut stat = v_flex().flex_none().gap_0().min_w_0();
    if let Some(width) = slot_width {
        stat = stat.w(px(width));
    }
    let value = div()
        .min_w_0()
        .truncate()
        .line_height(relative(1.0))
        .text_size(px(value_font_size))
        .font_bold()
        .text_color(value_color)
        .child(value);
    stat.child(
        div()
            .text_xs()
            .line_height(relative(1.0))
            .text_color(label_color)
            .child(label),
    )
    .child(
        decorate_value(value)
            .id(gpui_kit::ElementId::Name(
                format!("market-stat-{label}").into(),
            ))
            .observed_ui(),
    )
}

fn placeholder_text(message: String, color: Hsla) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .min_w_0()
        .overflow_hidden()
        .text_sm()
        .text_color(color)
        .child(div().min_w_0().truncate().child(message))
        .into_any_element()
}

impl Render for MarketPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_exchange = self.exchange_gateway.is_some();
        let alert_message = self.exchange_alert_message();
        let alert_visible =
            visible_exchange_alert(alert_message.as_deref(), self.dismissed_alert.as_deref())
                .map(str::to_owned);

        // 纵向内边距与根间距为 960×760 下的整体布局预算服务：
        // 图表工作区由 market_workspace_height 统一分配，保证底部信息区
        // （≥ MARKET_BOTTOM_PANEL_MIN_HEIGHT）与错误横幅（EXCHANGE_ALERT_RESERVE_HEIGHT）
        // 始终有可用高度，交易面板固定 208px（设计允许区间 204–216px）。
        let mut root = v_flex().size_full().px_4().py(px(6.)).gap(px(3.));
        let workspace_height = market_workspace_height(
            window.viewport_size().height.as_f32(),
            alert_visible.is_some(),
        );
        if has_exchange {
            // 实时行情与 K 线依赖服务端代理外部行情源；未登录时也可通过公开
            // 接口默认展示 BTC/USDT 行情图。
            if let Some(message) = alert_visible {
                root = root.child(self.exchange_alert_banner(message, cx));
            }
            root = root
                .child(self.ticker_bar(cx))
                .child(self.market_workspace(window, cx, workspace_height))
                .child(self.trade_panel(cx))
                .child(self.market_bottom_panel(cx));
        } else if self.show_quote_management {
            root = root.child(self.market_bottom_panel(cx));
        }
        #[cfg(test)]
        let root = {
            let probe = self.chart_layout_probe.clone();
            root.on_children_prepainted(move |bounds, _, _| {
                probe.borrow_mut().root_children = bounds.to_vec();
            })
        };
        root
    }
}

/// 无头产品 UI 快照（`ui_snapshot`）使用的确定性界面夹具。
///
/// 仅测试构建可见：注入固定行情、K 线、盘口与仓位/委托数据，不读取本机凭证、
/// 不发网络请求、不包含任何真实密钥。
#[cfg(test)]
impl MarketPanel {
    /// 注入“数据就绪”界面夹具。
    pub(crate) fn apply_ui_fixture(&mut self) {
        self.reset_ui_fixture();
        self.install_ui_exchange_gateway();
        self.status = PanelStatus::Ready;
        self.ticker = Some(
            serde_json::from_str(
                r#"{"exchange":"binance","symbol":"BTC-USDT","price":"44310.99","change_percent":"-2.752","updated_at":"2026-12-18T08:00:00Z"}"#,
            )
            .expect("fixture ticker"),
        );
        self.order_book = Some(
            serde_json::from_str(
                r#"{"exchange":"binance","symbol":"BTC-USDT","last_update_id":1,"bids":[{"price":"44300.00","quantity":"1.5"},{"price":"44290.00","quantity":"1.6"},{"price":"44280.00","quantity":"1.7"},{"price":"44270.00","quantity":"1.8"},{"price":"44260.00","quantity":"1.9"}],"asks":[{"price":"44310.00","quantity":"2.0"},{"price":"44320.00","quantity":"2.2"},{"price":"44330.00","quantity":"2.4"},{"price":"44340.00","quantity":"2.6"},{"price":"44350.00","quantity":"2.8"}],"updated_at":"2026-12-18T08:00:00Z"}"#,
            )
            .expect("fixture order book"),
        );
        self.klines[0].series = Some(sample_ui_kline_series());
        self.positions = serde_json::from_str(
            r#"[{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","user_id":"00000000-0000-0000-0000-000000000000","symbol":"BTC-USDT","quantity":2,"avg_cost":"44000.00","market_price":"44310.99","market_value":"88621.98","unrealized_pnl":"621.98","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}]"#,
        )
        .expect("fixture positions");
        self.orders = serde_json::from_str(
            r#"[{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","user_id":"00000000-0000-0000-0000-000000000000","symbol":"BTC-USDT","side":"buy","quantity":2,"price":"44310.99","status":"pending","created_at":"2026-01-01T08:30:00Z","updated_at":"2026-01-01T08:30:00Z"}]"#,
        )
        .expect("fixture orders");
        self.positions_status = PanelStatus::Ready;
        self.orders_status = PanelStatus::Ready;
    }

    /// 安装只指向本地地址的交易所网关占位（不发起任何请求），使行情工作区按
    /// 已连接交易所的布局渲染。
    fn install_ui_exchange_gateway(&mut self) {
        if self.exchange_gateway.is_some() {
            return;
        }
        if let Ok(gateway) =
            crate::gateway::HttpGateway::new("http://127.0.0.1:3000".to_owned(), String::new())
        {
            self.exchange_gateway = Some(std::sync::Arc::new(gateway));
        }
    }

    /// 重置行情夹具到“无数据”初始态，避免场景之间互相污染。
    pub(crate) fn reset_ui_fixture(&mut self) {
        self.status = PanelStatus::Disconnected;
        self.ticker = None;
        self.ticker_error = None;
        self.order_book = None;
        self.order_book_error = None;
        self.positions.clear();
        self.orders.clear();
        self.positions_status = PanelStatus::Disconnected;
        self.orders_status = PanelStatus::Disconnected;
        for kline in &mut self.klines {
            kline.series = None;
            kline.error = None;
        }
    }

    /// 注入“行情拉取失败”界面夹具（错误态）：清空行情与图表数据，仅保留错误反馈。
    pub(crate) fn apply_ui_error_fixture(&mut self) {
        self.reset_ui_fixture();
        self.install_ui_exchange_gateway();
        self.status = PanelStatus::Error("行情服务暂时不可用".to_owned());
        self.ticker_error = Some("行情拉取失败：连接超时".to_owned());
        self.order_book_error = Some("盘口拉取失败：连接超时".to_owned());
        for kline in &mut self.klines {
            kline.error = Some("K 线拉取失败：连接超时".to_owned());
        }
    }

    /// 注入“数据加载中”界面夹具（加载态）：保留行情工作区布局，但行情、
    /// 盘口、图表与底部列表均处于 Loading，买卖按钮禁用并展示加载提示。
    pub(crate) fn apply_ui_loading_fixture(&mut self) {
        self.reset_ui_fixture();
        self.install_ui_exchange_gateway();
        self.status = PanelStatus::Loading;
        self.positions_status = PanelStatus::Loading;
        self.orders_status = PanelStatus::Loading;
    }
}

/// 生成确定性的 K 线夹具序列（44 根一分钟 K 线）。
#[cfg(test)]
fn sample_ui_kline_series() -> trade_contract::models::market::ExchangeKlineSeries {
    use chrono::{DateTime, Utc};
    use trade_contract::models::market::ExchangeKlineSeries;
    use trade_domain::models::market::{ExchangeKline, KlineInterval};

    let step = 60;
    let items = (0..44)
        .map(|index| {
            let base = 44_000 + index as i64 * 3;
            let open = Decimal::new(base, 2);
            let close = Decimal::new(base + if index % 2 == 0 { 5 } else { -5 }, 2);
            ExchangeKline {
                open_time: DateTime::from_timestamp(1_766_044_800 + index as i64 * step, 0)
                    .expect("fixture kline timestamp"),
                open,
                high: Decimal::new(base + 10, 2),
                low: Decimal::new(base - 10, 2),
                close,
                volume: Decimal::new(10_000 + index as i64, 2),
            }
        })
        .collect();
    ExchangeKlineSeries {
        exchange: "binance".to_owned(),
        symbol: "BTC-USDT".to_owned(),
        interval: KlineInterval::OneMinute,
        items,
        updated_at: DateTime::<Utc>::from_timestamp(1_766_100_000, 0)
            .expect("fixture update timestamp"),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::process::Command;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use chrono::{DateTime, Utc};
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, AsyncApp, Bounds, Entity, InputEvent as _, Keystroke,
        Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, QuitMode,
        ScrollDelta, ScrollEvent, WindowBounds, WindowOptions, point, px, size,
    };
    use rust_decimal::Decimal;
    use trade_contract::models::{
        market::{ExchangeKlineSeries, ExchangeOrderBook, ExchangeOrderBookLevel, ExchangeTicker},
        order::OrderResponse,
        position::PositionResponse,
    };
    use trade_domain::models::{
        market::{ExchangeKline, KlineInterval},
        order::{OrderSide, OrderStatus},
    };
    use uuid::Uuid;

    use super::chart::{
        HorizontalPaintKind, MACD_SECTION_HEIGHT, RSI_SECTION_HEIGHT, chart_body_height,
        chart_layout_with_indicators, chart_plot_width, paint_probe,
    };
    use super::{
        BottomTab, ChangeTone, MARKET_BOTTOM_PANEL_MIN_HEIGHT, MARKET_CHART_MIN_HEIGHT,
        MARKET_FIXED_VERTICAL_CHROME, MARKET_WORKSPACE_MIN_HEIGHT, MarketPanel,
        ORDER_BOOK_LEVEL_FONT_SIZE, ORDER_BOOK_MAX_VISIBLE_LEVELS, ORDER_BOOK_PRICE_FONT_SIZE,
        ORDER_BOOK_PRICE_ROW_HEIGHT, ORDER_BOOK_SPREAD_FONT_SIZE, OrderBookLiveState,
        TICKER_LATEST_PRICE_FONT_SIZE, TICKER_LATEST_PRICE_WIDTH, TICKER_OTHER_VALUE_FONT_SIZE,
        TRADE_PANEL_HEIGHT, TRADE_PANEL_MAX_HEIGHT, TRADE_PANEL_MAX_WIDTH, TRADE_PANEL_MIN_HEIGHT,
        TRADE_PANEL_PADDING_Y, TRADE_PARAM_GROUP_GAP, TRADE_PERCENT_BUTTON_WIDTH, TickerBanner,
        TickerBarStatus, TradeOrderType, TradeSide, compact_number, compact_quantity,
        cumulative_depths, current_position_text, default_trade_price, depth_ratio,
        exchange_alert_message, fetch_all_pending_orders, fetch_all_positions,
        format_change_percent, market_chart_height, market_workspace_height, order_book_live_state,
        order_book_visible_levels, order_side_label, order_status_label, position_direction,
        should_apply_listing_response, ticker_banner, ticker_bar_status, trade_estimated_fee_text,
        trade_max_buy_quantity, trade_order_price, trade_order_value_text, visible_exchange_alert,
    };
    use crate::app::{MarketTab, Page, TradeApp};
    use crate::gateway::{HttpGateway, OrderGateway, PositionGateway};
    use crate::ui::PanelStatus;

    const HEADLESS_RUNTIME_SCENARIO: &str = "TRADEX_HEADLESS_CHART_RUNTIME_SCENARIO";

    fn sample_ticker() -> ExchangeTicker {
        serde_json::from_str(
            r#"{"exchange":"binance","symbol":"BTC-USDT","price":"44310.99","change_percent":"-2.752","updated_at":"2026-12-18T08:00:00Z"}"#,
        )
        .expect("sample ticker is valid JSON")
    }

    fn sample_order_book() -> ExchangeOrderBook {
        serde_json::from_str(
            r#"{"exchange":"binance","symbol":"BTC-USDT","last_update_id":1,"bids":[{"price":"44300.00","quantity":"1.5"},{"price":"44290.00","quantity":"1.6"},{"price":"44280.00","quantity":"1.7"},{"price":"44270.00","quantity":"1.8"},{"price":"44260.00","quantity":"1.9"},{"price":"44250.00","quantity":"2.0"},{"price":"44240.00","quantity":"2.1"},{"price":"44230.00","quantity":"2.2"},{"price":"44220.00","quantity":"2.3"},{"price":"44210.00","quantity":"2.4"}],"asks":[{"price":"44310.00","quantity":"2.0"},{"price":"44320.00","quantity":"2.2"},{"price":"44330.00","quantity":"2.4"},{"price":"44340.00","quantity":"2.6"},{"price":"44350.00","quantity":"2.8"},{"price":"44360.00","quantity":"3.0"},{"price":"44370.00","quantity":"3.2"},{"price":"44380.00","quantity":"3.4"},{"price":"44390.00","quantity":"3.6"},{"price":"44400.00","quantity":"3.8"}],"updated_at":"2026-12-18T08:00:00Z"}"#,
        )
        .expect("sample order book is valid JSON")
    }

    fn sample_positions() -> Vec<PositionResponse> {
        serde_json::from_str(
            r#"[{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","user_id":"00000000-0000-0000-0000-000000000000","symbol":"BTC-USDT","quantity":2,"avg_cost":"44000.00","market_price":"44310.99","market_value":"88621.98","unrealized_pnl":"621.98","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}]"#,
        )
        .expect("sample positions are valid JSON")
    }

    fn sample_orders() -> Vec<OrderResponse> {
        serde_json::from_str(
            r#"[{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","user_id":"00000000-0000-0000-0000-000000000000","symbol":"BTC-USDT","side":"buy","quantity":2,"price":"44310.99","status":"pending","created_at":"2026-01-01T08:30:00Z","updated_at":"2026-01-01T08:30:00Z"}]"#,
        )
        .expect("sample orders are valid JSON")
    }

    fn many_positions(count: usize) -> Vec<PositionResponse> {
        let template = sample_positions().remove(0);
        (0..count)
            .map(|index| {
                let mut position = template.clone();
                position.id = Uuid::from_u128(index as u128 + 1);
                position.symbol = format!("POS{index:02}-USDT");
                position.quantity = index as i64 + 1;
                position
            })
            .collect()
    }

    fn many_orders(count: usize) -> Vec<OrderResponse> {
        let template = sample_orders().remove(0);
        (0..count)
            .map(|index| {
                let mut order = template.clone();
                order.id = Uuid::from_u128(index as u128 + 1);
                order.symbol = format!("ORD{index:02}-USDT");
                order
            })
            .collect()
    }

    struct CountingListingGateway {
        position_requests: Arc<AtomicUsize>,
        order_requests: Arc<AtomicUsize>,
    }

    impl PositionGateway for CountingListingGateway {
        fn list_positions(
            &self,
            page: u32,
            page_size: u32,
            _user_id: Option<Uuid>,
        ) -> Result<trade_contract::models::position::PositionPage, crate::gateway::GatewayError>
        {
            self.position_requests.fetch_add(1, Ordering::SeqCst);
            Ok(trade_contract::models::position::PositionPage {
                items: Vec::new(),
                page,
                page_size,
                total: 0,
            })
        }

        fn create_position(
            &self,
            _request: trade_contract::models::position::CreatePositionRequest,
        ) -> Result<PositionResponse, crate::gateway::GatewayError> {
            unreachable!()
        }

        fn update_position(
            &self,
            _id: Uuid,
            _request: trade_contract::models::position::UpdatePositionRequest,
        ) -> Result<PositionResponse, crate::gateway::GatewayError> {
            unreachable!()
        }

        fn delete_position(&self, _id: Uuid) -> Result<(), crate::gateway::GatewayError> {
            unreachable!()
        }

        fn binance_positions(
            &self,
            _request: trade_contract::models::binance::BinanceAccountPositionsRequest,
        ) -> Result<
            trade_contract::models::binance::BinancePositionList,
            crate::gateway::GatewayError,
        > {
            unreachable!()
        }
    }

    impl OrderGateway for CountingListingGateway {
        fn list_orders(
            &self,
            page: u32,
            page_size: u32,
            _status: Option<OrderStatus>,
        ) -> Result<trade_contract::models::order::OrderPage, crate::gateway::GatewayError>
        {
            self.order_requests.fetch_add(1, Ordering::SeqCst);
            Ok(trade_contract::models::order::OrderPage {
                items: Vec::new(),
                page,
                page_size,
                total: 0,
            })
        }
    }

    fn panel_has_chart_layout(panel: &Entity<MarketPanel>, cx: &AsyncApp, body: f32) -> bool {
        panel.read_with(cx, |panel, _| {
            chart_layout_with_indicators(body, panel.show_indicators).is_some()
        })
    }

    fn require_bounds_inside_window(
        bounds: Bounds<gpui_kit::Pixels>,
        width: f32,
        height: f32,
        label: &str,
    ) -> Result<(), String> {
        let left = bounds.origin.x.as_f32();
        let top = bounds.origin.y.as_f32();
        let right = left + bounds.size.width.as_f32();
        let bottom = top + bounds.size.height.as_f32();
        if bounds.size.width.as_f32() <= 0.0
            || bounds.size.height.as_f32() <= 0.0
            || left < -0.5
            || top < -0.5
            || right > width + 0.5
            || bottom > height + 0.5
        {
            return Err(format!(
                "{label} bounds {left:.1}..={right:.1} x {top:.1}..={bottom:.1} overflowed {width:.0}x{height:.0} window"
            ));
        }
        Ok(())
    }

    fn sample_series(
        interval: KlineInterval,
        count: usize,
        degenerate: bool,
    ) -> ExchangeKlineSeries {
        let step = match interval {
            KlineInterval::OneMinute => 60,
            KlineInterval::FiveMinutes => 300,
            KlineInterval::FifteenMinutes => 900,
            KlineInterval::OneHour => 3_600,
            KlineInterval::FourHours => 14_400,
            KlineInterval::OneDay => 86_400,
        };
        let items = (0..count)
            .map(|index| {
                let base = 44_000 + index as i64 * 3;
                let open = Decimal::new(base, 2);
                let close = Decimal::new(base + if index % 2 == 0 { 5 } else { -5 }, 2);
                let high = if degenerate {
                    open
                } else {
                    Decimal::new(base + 10, 2)
                };
                let low = if degenerate {
                    open
                } else {
                    Decimal::new(base - 10, 2)
                };
                ExchangeKline {
                    open_time: DateTime::from_timestamp(1_766_044_800 + index as i64 * step, 0)
                        .expect("valid kline timestamp"),
                    open,
                    high,
                    low,
                    close,
                    volume: if degenerate {
                        Decimal::ZERO
                    } else {
                        Decimal::new(10_000 + index as i64, 2)
                    },
                }
            })
            .collect();
        ExchangeKlineSeries {
            exchange: "binance".to_owned(),
            symbol: "BTC-USDT".to_owned(),
            interval,
            items,
            updated_at: DateTime::<Utc>::from_timestamp(1_766_100_000, 0)
                .expect("valid update timestamp"),
        }
    }

    fn install_public_gateway(panel: &mut MarketPanel) {
        let gateway = HttpGateway::new("http://127.0.0.1:3000".to_owned(), String::new())
            .expect("valid public gateway");
        panel.exchange_gateway = Some(Arc::new(gateway));
    }

    #[derive(Clone, Copy)]
    enum PanelKind {
        Spot,
        Futures,
        UsStockToken,
    }

    fn create_panel(
        kind: PanelKind,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<MarketPanel>,
    ) -> MarketPanel {
        let mut panel = match kind {
            PanelKind::Spot => MarketPanel::new(window, cx),
            PanelKind::Futures => MarketPanel::new_binance_futures(window, cx),
            PanelKind::UsStockToken => MarketPanel::new_okx_stock_token(window, cx),
        };
        install_public_gateway(&mut panel);
        panel.ticker = Some(sample_ticker());
        panel.klines[0].series = Some(sample_series(KlineInterval::OneMinute, 40, false));
        panel
    }

    async fn open_panel_window(
        cx: &mut AsyncApp,
        kind: PanelKind,
        width: f32,
        height: f32,
    ) -> Result<(AnyWindowHandle, Entity<MarketPanel>), String> {
        let opening = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(width), px(height)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| create_panel(kind, window, cx)),
            )
        });
        let (window, panel) = opening.await.map_err(|error| error.to_string())?;
        Ok((window, panel))
    }

    async fn open_trade_app_window(
        cx: &mut AsyncApp,
        width: f32,
        height: f32,
    ) -> Result<(AnyWindowHandle, Entity<TradeApp>), String> {
        let opening = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(width), px(height)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| TradeApp::new_for_test(window, cx)),
            )
        });
        let (window, app) = opening.await.map_err(|error| error.to_string())?;
        Ok((window, app))
    }

    async fn verify_bottom_list_scrolls_to_last(
        window: AnyWindowHandle,
        market: &Entity<MarketPanel>,
        width: f32,
        height: f32,
        label: &str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let (handle, last_index) = market.read_with(cx, |panel, _| match panel.bottom_tab {
            BottomTab::Positions => (
                panel.positions_scroll_handle.clone(),
                panel.positions.len().saturating_sub(1),
            ),
            BottomTab::Orders => (
                panel.orders_scroll_handle.clone(),
                panel.orders.len().saturating_sub(1),
            ),
            BottomTab::Quotes => unreachable!(),
        });
        let list_bounds = handle.bounds();
        let max_offset = handle.max_offset().y.as_f32();
        if list_bounds.size.height.as_f32() <= 0.0 || max_offset <= 0.0 {
            return Err(format!(
                "{label} bottom list was not scrollable at {width:.0}x{height:.0} (height={:.1}, max_offset={max_offset:.1})",
                list_bounds.size.height.as_f32()
            ));
        }
        require_bounds_inside_window(list_bounds, width, height, &format!("{label} bottom list"))?;
        let last_bounds = handle
            .bounds_for_item(last_index)
            .ok_or_else(|| format!("{label} bottom list did not measure last row"))?;
        let list_top = list_bounds.origin.y.as_f32();
        let list_bottom = list_top + list_bounds.size.height.as_f32();
        let last_bottom_before = last_bounds.origin.y.as_f32()
            + last_bounds.size.height.as_f32()
            + handle.offset().y.as_f32();
        if last_bottom_before <= list_bottom + 0.5 {
            return Err(format!(
                "{label} last row was already fully visible before scrolling"
            ));
        }
        let center = point(
            px(list_bounds.origin.x.as_f32() + list_bounds.size.width.as_f32() / 2.0),
            px(list_top + list_bounds.size.height.as_f32() / 2.0),
        );
        scroll_down_at(window, center, cx)?;
        draw_window_frame(window, cx)?;
        let offset = handle.offset().y.as_f32();
        if offset >= -0.5 || (offset + max_offset).abs() > 1.0 {
            return Err(format!(
                "{label} scroll did not reach the end: offset={offset:.1} max_offset={max_offset:.1}"
            ));
        }
        let last_bounds = handle
            .bounds_for_item(last_index)
            .ok_or_else(|| format!("{label} bottom list lost last row after scroll"))?;
        let last_top = last_bounds.origin.y.as_f32() + offset;
        let last_bottom = last_top + last_bounds.size.height.as_f32();
        // 列表可视高度可能小于单行 24px，此时仍要求末行滚动到列表底部且
        // 至少有一部分落在可视区域内，确保最后一条记录可被访问。
        let fully_visible = list_bounds.size.height.as_f32() >= last_bounds.size.height.as_f32();
        if last_bottom > list_bottom + 0.5
            || last_bottom <= list_top + 0.5
            || last_top >= list_bottom - 0.5
            || (fully_visible && last_top < list_top - 0.5)
        {
            return Err(format!(
                "{label} last row {last_top:.1}..={last_bottom:.1} was not reachable inside list {list_top:.1}..={list_bottom:.1} after scrolling"
            ));
        }
        Ok(())
    }

    fn configure_ready_trade_app(app: &Entity<TradeApp>, cx: &mut AsyncApp) {
        app.update(cx, |app, cx| {
            app.page = Page::Market;
            app.market_tab = MarketTab::Spot;
            app.market.update(cx, |panel, cx| {
                install_public_gateway(panel);
                panel.ticker = Some(sample_ticker());
                panel.ticker_error = None;
                panel.order_book = Some(sample_order_book());
                panel.order_book_error = None;
                panel.sync_trade_price_from_market(cx);
                for state in &mut panel.klines {
                    state.series = Some(sample_series(state.interval, 40, false));
                    state.error = None;
                }
                panel.positions = sample_positions();
                panel.positions_status = PanelStatus::Ready;
                panel.orders = sample_orders();
                panel.orders_status = PanelStatus::Ready;
                panel.chart_tab = super::ChartTab::Intraday;
                panel.hovered_kline = None;
                cx.notify();
            });
            cx.notify();
        });
    }

    fn draw_window_frame(window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<(), String> {
        window
            .update(cx, |_, window, app| {
                window.refresh();
                window.draw(app).clear(app);
            })
            .map_err(|error| error.to_string())
    }

    async fn draw_frames(
        window: AnyWindowHandle,
        panel: &Entity<MarketPanel>,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        for _ in 0..3 {
            draw_frame(window, panel, cx)?;
        }
        Ok(())
    }

    fn draw_frame(
        window: AnyWindowHandle,
        panel: &Entity<MarketPanel>,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        panel.update(cx, |_, cx| cx.notify());
        draw_window_frame(window, cx)
    }

    fn replace_trade_price_text(
        window: AnyWindowHandle,
        market: &Entity<MarketPanel>,
        text: &str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        window
            .update(cx, |_, window, app| {
                market.update(app, |panel, cx| {
                    let input = panel.trade_price.clone();
                    input.update(cx, |state, cx| {
                        state.replace_all(text.to_owned(), window, cx);
                    });
                });
            })
            .map_err(|error| error.to_string())
    }

    fn type_text_at(
        window: AnyWindowHandle,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        text: &str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        click_at(window, position, cx)?;
        window
            .update(cx, |_, window, app| {
                for ch in text.chars() {
                    let key = match ch {
                        '0' => "0",
                        '1' => "1",
                        '2' => "2",
                        '3' => "3",
                        '4' => "4",
                        '5' => "5",
                        '6' => "6",
                        '7' => "7",
                        '8' => "8",
                        '9' => "9",
                        _ => continue,
                    };
                    if let Ok(keystroke) = Keystroke::parse(key) {
                        window.dispatch_keystroke(keystroke, app);
                    }
                }
            })
            .map_err(|error| error.to_string())
    }

    fn press_key_at(
        window: AnyWindowHandle,
        key: &'static str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let keystroke = Keystroke::parse(key).map_err(|error| error.to_string())?;
        window
            .update(cx, |_, window, app| {
                window.dispatch_keystroke(keystroke, app);
            })
            .map_err(|error| error.to_string())
    }

    fn click_at(
        window: AnyWindowHandle,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        window
            .update(cx, |_, window, app| {
                window.dispatch_event(
                    MouseDownEvent {
                        position,
                        modifiers: Modifiers::default(),
                        button: MouseButton::Left,
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    app,
                );
                window.dispatch_event(
                    MouseUpEvent {
                        position,
                        modifiers: Modifiers::default(),
                        button: MouseButton::Left,
                        click_count: 1,
                    }
                    .to_platform_input(),
                    app,
                );
            })
            .map_err(|error| error.to_string())
    }

    fn scroll_down_at(
        window: AnyWindowHandle,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        window
            .update(cx, |_, window, app| {
                window.dispatch_event(
                    MouseMoveEvent {
                        position,
                        pressed_button: None,
                        modifiers: Modifiers::default(),
                    }
                    .to_platform_input(),
                    app,
                );
                window.dispatch_event(
                    ScrollEvent {
                        position,
                        delta: ScrollDelta::Pixels(point(px(0.), px(-10_000.))),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    app,
                );
            })
            .map_err(|error| error.to_string())
    }

    async fn resize_and_draw(
        window: AnyWindowHandle,
        panel: &Entity<MarketPanel>,
        width: f32,
        height: f32,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        window
            .update(cx, |_, window, app| {
                window.resize(size(px(width), px(height)));
                window.bounds_changed(app);
            })
            .map_err(|error| error.to_string())?;
        draw_frames(window, panel, cx).await
    }

    fn chart_body(panel: &Entity<MarketPanel>, cx: &AsyncApp) -> Option<f32> {
        panel.read_with(cx, |panel, _| panel.chart_body_height.get())
    }

    fn canvas_right_edge(panel: &Entity<MarketPanel>, cx: &AsyncApp, total: usize) -> f32 {
        let plot = panel.read_with(cx, |panel, _| panel.chart_plot.get());
        let mut low = 0.0_f32;
        let mut high = 16_000.0_f32;
        while high - low > 0.5 {
            let mid = (low + high) / 2.0;
            if plot.hover_index_even(mid, total).is_some() {
                low = mid;
            } else {
                high = mid;
            }
        }
        low
    }

    fn expected_body_for_viewport(viewport_height: f32) -> f32 {
        chart_body_height(market_chart_height(viewport_height))
            .expect("viewport height produced invalid chart body height")
    }

    /// 按布局预算计算指定视口与告警状态下的图表主体高度。
    fn expected_body_for(viewport_height: f32, alert_visible: bool) -> f32 {
        chart_body_height(market_workspace_height(viewport_height, alert_visible))
            .expect("layout budget produced invalid chart body height")
    }

    fn expected_standard_body() -> f32 {
        expected_body_for_viewport(1000.0)
    }

    fn require_chart_body(body: Option<f32>, context: &str) -> Result<f32, String> {
        body.ok_or_else(|| format!("{context} did not produce a measured chart body height"))
    }

    fn require_inside(
        container: Bounds<gpui_kit::Pixels>,
        child: Bounds<gpui_kit::Pixels>,
        label: &str,
    ) -> Result<(), String> {
        let left = container.origin.x.as_f32();
        let right = left + container.size.width.as_f32();
        let child_left = child.origin.x.as_f32();
        let child_right = child_left + child.size.width.as_f32();
        if child.size.width.as_f32() <= 0.0
            || child.size.height.as_f32() <= 0.0
            || child_left < left - 0.5
            || child_right > right + 0.5
        {
            return Err(format!(
                "{label} bounds {child_left:.1}..={child_right:.1} escaped chart header {left:.1}..={right:.1}"
            ));
        }
        Ok(())
    }

    fn require_chart_toolbar(
        header: Bounds<gpui_kit::Pixels>,
        symbol_tabs: &[Bounds<gpui_kit::Pixels>],
        expected_symbol_tabs: usize,
        period_tabs: &[Bounds<gpui_kit::Pixels>],
        indicator: Option<Bounds<gpui_kit::Pixels>>,
        label: &str,
    ) -> Result<(), String> {
        if symbol_tabs.len() != expected_symbol_tabs {
            return Err(format!(
                "{label} rendered {} symbol buttons instead of {expected_symbol_tabs}",
                symbol_tabs.len()
            ));
        }
        if period_tabs.len() != 7 {
            return Err(format!(
                "{label} rendered {} period buttons instead of 7",
                period_tabs.len()
            ));
        }
        let mut previous_right = f32::NEG_INFINITY;
        for (index, bounds) in symbol_tabs.iter().copied().enumerate() {
            require_inside(header, bounds, &format!("{label} symbol button {index}"))?;
            let left = bounds.origin.x.as_f32();
            if left < previous_right - 0.5 {
                return Err(format!(
                    "{label} symbol button {index} overlapped the previous control"
                ));
            }
            previous_right = left + bounds.size.width.as_f32();
        }
        for (index, bounds) in period_tabs.iter().copied().enumerate() {
            require_inside(header, bounds, &format!("{label} period button {index}"))?;
            let left = bounds.origin.x.as_f32();
            if left < previous_right - 0.5 {
                return Err(format!(
                    "{label} period button {index} overlapped the previous button"
                ));
            }
            previous_right = left + bounds.size.width.as_f32();
        }
        let indicator =
            indicator.ok_or_else(|| format!("{label} did not expose indicator button bounds"))?;
        require_inside(header, indicator, &format!("{label} indicator button"))?;
        if indicator.origin.x.as_f32() < previous_right - 0.5 {
            return Err(format!(
                "{label} indicator button overlapped the last period button"
            ));
        }
        Ok(())
    }

    fn require_horizontal_row_inside(
        row: &[Bounds<gpui_kit::Pixels>],
        panel: Bounds<gpui_kit::Pixels>,
        label: &str,
    ) -> Result<(), String> {
        let panel_left = panel.origin.x.as_f32();
        let panel_top = panel.origin.y.as_f32();
        let panel_right = panel_left + panel.size.width.as_f32();
        let panel_bottom = panel_top + panel.size.height.as_f32();
        let mut items: Vec<(f32, f32)> = row
            .iter()
            .copied()
            .filter(|bounds| bounds.size.width.as_f32() > 0.0)
            .map(|bounds| {
                let left = bounds.origin.x.as_f32();
                (left, left + bounds.size.width.as_f32())
            })
            .collect();
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut previous_right = f32::NEG_INFINITY;
        for (index, (left, right)) in items.into_iter().enumerate() {
            if left < panel_left - 0.5 || right > panel_right + 0.5 {
                return Err(format!(
                    "{label} child {index} bounds {left:.1}..={right:.1} escaped trade panel {panel_left:.1}..={panel_right:.1}"
                ));
            }
            if left < previous_right - 0.5 {
                return Err(format!(
                    "{label} child {index} at {left:.1} overlapped previous control ending at {previous_right:.1}"
                ));
            }
            previous_right = right;
        }
        for (index, bounds) in row.iter().copied().enumerate() {
            let top = bounds.origin.y.as_f32();
            let bottom = top + bounds.size.height.as_f32();
            if bounds.size.width.as_f32() > 0.0
                && (top < panel_top - 0.5 || bottom > panel_bottom + 0.5)
            {
                return Err(format!(
                    "{label} child {index} bounds {top:.1}..={bottom:.1} escaped trade panel {panel_top:.1}..={panel_bottom:.1}"
                ));
            }
        }
        Ok(())
    }

    fn require_bounds_contained(
        container: Bounds<gpui_kit::Pixels>,
        child: Bounds<gpui_kit::Pixels>,
        label: &str,
    ) -> Result<(), String> {
        let container_left = container.origin.x.as_f32();
        let container_top = container.origin.y.as_f32();
        let container_right = container_left + container.size.width.as_f32();
        let container_bottom = container_top + container.size.height.as_f32();
        let left = child.origin.x.as_f32();
        let top = child.origin.y.as_f32();
        let right = left + child.size.width.as_f32();
        let bottom = top + child.size.height.as_f32();
        if child.size.width.as_f32() <= 0.0
            || child.size.height.as_f32() <= 0.0
            || left < container_left - 0.5
            || right > container_right + 0.5
            || top < container_top - 0.5
            || bottom > container_bottom + 0.5
        {
            return Err(format!(
                "{label} bounds {left:.1}..={right:.1} x {top:.1}..={bottom:.1} was outside container {container_left:.1}..={container_right:.1} x {container_top:.1}..={container_bottom:.1}"
            ));
        }
        Ok(())
    }

    fn require_trade_panel_controls(
        panel: &Entity<MarketPanel>,
        cx: &AsyncApp,
        panel_bounds: Bounds<gpui_kit::Pixels>,
        label: &str,
    ) -> Result<(), String> {
        let (
            row_children,
            row_bounds,
            order_type_trigger,
            side_buttons,
            percent_buttons,
            percent_labels,
            percent_group_bounds,
            param_dividers,
            price_bounds,
            quantity_bounds,
            field_labels,
            info_labels,
            info_values,
            display_symbol,
        ) = panel.read_with(cx, |panel, _| {
            let probe = panel.chart_layout_probe.borrow();
            (
                probe.trade_panel_row_children.clone(),
                probe.trade_panel_row_bounds,
                probe.trade_order_type_trigger,
                probe.trade_side_buttons,
                probe.trade_percent_buttons.clone(),
                probe.trade_percent_labels.clone(),
                probe.trade_percent_group_bounds,
                probe.trade_param_dividers.clone(),
                probe.trade_price_bounds,
                probe.trade_quantity_bounds,
                probe.trade_field_labels.clone(),
                probe.trade_info_labels.clone(),
                probe.trade_info_values.clone(),
                panel.display_symbol,
            )
        });
        let base_asset = display_symbol
            .split('/')
            .next()
            .filter(|asset| !asset.is_empty())
            .unwrap_or(display_symbol);
        if row_children.iter().any(Vec::is_empty) {
            let counts: Vec<usize> = row_children.iter().map(Vec::len).collect();
            return Err(format!(
                "{label} did not expose all six trade panel rows (children per row={counts:?})"
            ));
        }
        for (index, children) in row_children.iter().enumerate() {
            require_horizontal_row_inside(children, panel_bounds, &format!("{label} row {index}"))?;
        }

        let panel_left = panel_bounds.origin.x.as_f32();
        let panel_top = panel_bounds.origin.y.as_f32();
        let panel_right = panel_left + panel_bounds.size.width.as_f32();
        let panel_bottom = panel_top + panel_bounds.size.height.as_f32();
        // on_prepaint 位于卡片 1px 边框内侧，补回上下边框得到最终渲染高度。
        let rendered_panel_height = panel_bounds.size.height.as_f32() + 2.0;
        if !(TRADE_PANEL_MIN_HEIGHT..=TRADE_PANEL_MAX_HEIGHT).contains(&rendered_panel_height) {
            return Err(format!(
                "{label} rendered trade panel height {rendered_panel_height:.1}px was outside design range {TRADE_PANEL_MIN_HEIGHT:.1}..={TRADE_PANEL_MAX_HEIGHT:.1}px"
            ));
        }
        let row_bounds: Vec<Bounds<gpui_kit::Pixels>> = row_bounds
            .iter()
            .enumerate()
            .map(|(index, bounds)| {
                bounds.ok_or_else(|| format!("{label} did not measure trade panel row {index}"))
            })
            .collect::<Result<_, _>>()?;
        for (index, bounds) in row_bounds.iter().copied().enumerate() {
            let left = bounds.origin.x.as_f32();
            let top = bounds.origin.y.as_f32();
            let right = left + bounds.size.width.as_f32();
            let bottom = top + bounds.size.height.as_f32();
            if bounds.size.width.as_f32() <= 0.0
                || bounds.size.height.as_f32() <= 0.0
                || left < panel_left - 0.5
                || right > panel_right + 0.5
                || top < panel_top - 0.5
                || bottom > panel_bottom + 0.5
            {
                return Err(format!(
                    "{label} row {index} bounds {left:.1}..={right:.1} x {top:.1}..={bottom:.1} escaped panel {panel_left:.1}..={panel_right:.1} x {panel_top:.1}..={panel_bottom:.1}"
                ));
            }
        }
        for index in 0..row_bounds.len() - 1 {
            let upper_bottom =
                row_bounds[index].origin.y.as_f32() + row_bounds[index].size.height.as_f32();
            let lower_top = row_bounds[index + 1].origin.y.as_f32();
            if lower_top < upper_bottom - 0.5 {
                return Err(format!(
                    "{label} row {} top {lower_top:.1} overlapped row {index} bottom {upper_bottom:.1}",
                    index + 1
                ));
            }
        }
        // 固定高度卡片内为跨平台字形/控件度量差异保留最小纵向余量，避免贴边裁切。
        let content_top = row_bounds[0].origin.y.as_f32();
        let content_bottom = row_bounds[row_bounds.len() - 1].origin.y.as_f32()
            + row_bounds[row_bounds.len() - 1].size.height.as_f32();
        let content_height = content_bottom - content_top;
        let available_content_height =
            panel_bounds.size.height.as_f32() - TRADE_PANEL_PADDING_Y * 2.0;
        let vertical_slack = available_content_height - content_height;
        if vertical_slack < 4.0 {
            return Err(format!(
                "{label} trade panel content height {content_height:.1}px left only {vertical_slack:.1}px vertical slack inside {available_content_height:.1}px content area"
            ));
        }

        // 参数行按组分隔：相邻参数行之间应有足够间距并存在贯穿参数区宽度的分隔线。
        for index in 0..3 {
            let upper_bottom =
                row_bounds[index].origin.y.as_f32() + row_bounds[index].size.height.as_f32();
            let lower_top = row_bounds[index + 1].origin.y.as_f32();
            let spacing = lower_top - upper_bottom;
            if spacing < TRADE_PARAM_GROUP_GAP * 2.0 + 1.0 - 0.5 {
                return Err(format!(
                    "{label} parameter rows {index} and {} were only separated by {spacing:.1}px",
                    index + 1
                ));
            }
            if spacing < 8.0 {
                return Err(format!(
                    "{label} parameter rows {index} and {} spacing {spacing:.1}px was below 8px",
                    index + 1
                ));
            }
        }
        if param_dividers.len() != 3 {
            return Err(format!(
                "{label} rendered {} parameter dividers instead of 3",
                param_dividers.len()
            ));
        }
        let mut sorted_dividers = param_dividers.clone();
        sorted_dividers.sort_by(|a, b| a.origin.y.as_f32().total_cmp(&b.origin.y.as_f32()));
        for (index, divider) in sorted_dividers.iter().copied().enumerate() {
            require_bounds_contained(
                panel_bounds,
                divider,
                &format!("{label} parameter divider {index}"),
            )?;
            if (divider.size.height.as_f32() - 1.0).abs() > 0.5 {
                return Err(format!(
                    "{label} parameter divider {index} height {:.1}px was not 1px",
                    divider.size.height.as_f32()
                ));
            }
            if (divider.size.width.as_f32() - row_bounds[0].size.width.as_f32()).abs() > 1.0 {
                return Err(format!(
                    "{label} parameter divider {index} width {:.1}px did not span parameter area {:.1}px",
                    divider.size.width.as_f32(),
                    row_bounds[0].size.width.as_f32()
                ));
            }
            let upper_bottom =
                row_bounds[index].origin.y.as_f32() + row_bounds[index].size.height.as_f32();
            let lower_top = row_bounds[index + 1].origin.y.as_f32();
            let divider_top = divider.origin.y.as_f32();
            let divider_bottom = divider_top + divider.size.height.as_f32();
            if divider_top < upper_bottom - 0.5 || divider_bottom > lower_top + 0.5 {
                return Err(format!(
                    "{label} parameter divider {index} {divider_top:.1}..={divider_bottom:.1} did not sit between rows {upper_bottom:.1}..={lower_top:.1}"
                ));
            }
            if divider_top - upper_bottom < TRADE_PARAM_GROUP_GAP - 0.5
                || lower_top - divider_bottom < TRADE_PARAM_GROUP_GAP - 0.5
            {
                return Err(format!(
                    "{label} parameter divider {index} left less than {TRADE_PARAM_GROUP_GAP:.1}px gap from adjacent rows"
                ));
            }
        }

        let expected_field_labels = vec![
            "类型".to_owned(),
            "价格 (USDT)".to_owned(),
            format!("数量 ({base_asset})"),
            "比例".to_owned(),
        ];
        if field_labels != expected_field_labels {
            return Err(format!(
                "{label} rendered unexpected parameter labels {field_labels:?} for {display_symbol}"
            ));
        }
        if info_labels != ["可用余额", "可买数量", "预估手续费", "当前仓位", "订单价值"]
        {
            return Err(format!(
                "{label} rendered unexpected trade info labels {info_labels:?}"
            ));
        }
        let expected_max_buy = format!("-- {base_asset}");
        if info_values.len() != 5
            || info_values[0] != "-- USDT"
            || info_values[1] != expected_max_buy
            || !info_values[2].ends_with(" USDT")
            || !info_values[4].ends_with(" USDT")
        {
            return Err(format!(
                "{label} rendered unexpected trade info values {info_values:?} for {display_symbol}"
            ));
        }

        let order_type_trigger = order_type_trigger
            .ok_or_else(|| format!("{label} did not expose order type dropdown trigger"))?;
        let price_bounds =
            price_bounds.ok_or_else(|| format!("{label} did not expose editable price input"))?;
        let quantity_bounds = quantity_bounds
            .ok_or_else(|| format!("{label} did not expose editable quantity input"))?;

        let mut param_control_bounds: Vec<Bounds<gpui_kit::Pixels>> = Vec::new();
        let mut param_label_bounds: Vec<Bounds<gpui_kit::Pixels>> = Vec::new();
        for index in 0..4 {
            let mut children: Vec<Bounds<gpui_kit::Pixels>> = row_children[index]
                .iter()
                .copied()
                .filter(|bounds| {
                    bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0
                })
                .collect();
            if children.len() != 2 {
                return Err(format!(
                    "{label} parameter row {index} rendered {} visible children instead of label + control",
                    children.len()
                ));
            }
            children.sort_by(|a, b| a.origin.x.as_f32().total_cmp(&b.origin.x.as_f32()));
            let label_bounds = children[0];
            let control_bounds = children[1];
            let row = row_bounds[index];
            require_bounds_contained(
                row,
                label_bounds,
                &format!("{label} parameter row {index} label"),
            )?;
            require_bounds_contained(
                row,
                control_bounds,
                &format!("{label} parameter row {index} control"),
            )?;
            let label_right = label_bounds.origin.x.as_f32() + label_bounds.size.width.as_f32();
            let control_left = control_bounds.origin.x.as_f32();
            if label_right > control_left + 0.5 {
                return Err(format!(
                    "{label} parameter row {index} label right {label_right:.1} overlapped control left {control_left:.1}"
                ));
            }
            param_label_bounds.push(label_bounds);
            param_control_bounds.push(control_bounds);
        }
        for index in 1..4 {
            if (param_label_bounds[index].origin.x.as_f32()
                - param_label_bounds[0].origin.x.as_f32())
            .abs()
                > 0.5
            {
                return Err(format!(
                    "{label} parameter label {index} was not left-aligned with label 0"
                ));
            }
            if (param_label_bounds[index].size.width.as_f32()
                - param_label_bounds[0].size.width.as_f32())
            .abs()
                > 0.5
            {
                return Err(format!(
                    "{label} parameter label {index} width {:.1}px did not match label 0 width {:.1}px",
                    param_label_bounds[index].size.width.as_f32(),
                    param_label_bounds[0].size.width.as_f32()
                ));
            }
            if (param_control_bounds[index].origin.x.as_f32()
                - param_control_bounds[0].origin.x.as_f32())
            .abs()
                > 0.5
            {
                return Err(format!(
                    "{label} parameter control {index} was not left-aligned with control 0"
                ));
            }
        }
        for index in 1..3 {
            if (param_control_bounds[index].size.width.as_f32()
                - param_control_bounds[0].size.width.as_f32())
            .abs()
                > 1.0
            {
                return Err(format!(
                    "{label} parameter control {index} width {:.1}px did not match control 0 width {:.1}px",
                    param_control_bounds[index].size.width.as_f32(),
                    param_control_bounds[0].size.width.as_f32()
                ));
            }
        }
        require_bounds_contained(
            param_control_bounds[0],
            order_type_trigger,
            &format!("{label} order type dropdown trigger"),
        )?;
        require_bounds_contained(
            param_control_bounds[1],
            price_bounds,
            &format!("{label} price input"),
        )?;
        require_bounds_contained(
            param_control_bounds[2],
            quantity_bounds,
            &format!("{label} quantity input"),
        )?;

        if percent_buttons.len() != 5 {
            return Err(format!(
                "{label} rendered {} percent buttons instead of 5",
                percent_buttons.len()
            ));
        }
        let mut sorted_percent_buttons = percent_buttons.clone();
        sorted_percent_buttons.sort_by(|a, b| a.origin.x.as_f32().total_cmp(&b.origin.x.as_f32()));
        let mut previous_right = f32::NEG_INFINITY;
        let mut min_button_width = f32::INFINITY;
        let mut max_button_width = 0.0_f32;
        for (index, bounds) in sorted_percent_buttons.iter().copied().enumerate() {
            require_bounds_contained(
                param_control_bounds[3],
                bounds,
                &format!("{label} percent button {index}"),
            )?;
            let left = bounds.origin.x.as_f32();
            if left < previous_right - 0.5 {
                return Err(format!(
                    "{label} percent button {index} at {left:.1} overlapped previous button ending at {previous_right:.1}"
                ));
            }
            let width = bounds.size.width.as_f32();
            min_button_width = min_button_width.min(width);
            max_button_width = max_button_width.max(width);
            previous_right = left + width;
        }
        if max_button_width - min_button_width > 1.0 {
            return Err(format!(
                "{label} percent buttons were not equal width ({min_button_width:.1}px vs {max_button_width:.1}px)"
            ));
        }
        if min_button_width < 36.0 {
            return Err(format!(
                "{label} percent button width {min_button_width:.1}px was below 36px"
            ));
        }
        if max_button_width > 80.0 {
            return Err(format!(
                "{label} percent button width {max_button_width:.1}px grew beyond compact width cap"
            ));
        }
        if (min_button_width - TRADE_PERCENT_BUTTON_WIDTH).abs() > 1.0 {
            return Err(format!(
                "{label} percent button width {min_button_width:.1}px did not match {TRADE_PERCENT_BUTTON_WIDTH:.1}px"
            ));
        }
        let expected_percent_labels = ["0%", "25%", "50%", "75%", "100%"];
        if percent_labels.len() != expected_percent_labels.len() {
            return Err(format!(
                "{label} rendered {} percent button labels instead of 5",
                percent_labels.len()
            ));
        }
        let mut sorted_percent_labels = percent_labels.clone();
        sorted_percent_labels
            .sort_by(|a, b| a.1.origin.x.as_f32().total_cmp(&b.1.origin.x.as_f32()));
        // Button xsmall 左右内边距均为 px_1 (4px)，文字必须完整落在该内容区内。
        let percent_button_padding_x = 4.0_f32;
        for (index, (button, (text, text_bounds))) in sorted_percent_buttons
            .iter()
            .copied()
            .zip(sorted_percent_labels.iter())
            .enumerate()
        {
            let expected_text = expected_percent_labels[index];
            if text != expected_text {
                return Err(format!(
                    "{label} percent button {index} label was {text:?} instead of {expected_text:?}"
                ));
            }
            let button_left = button.origin.x.as_f32();
            let button_top = button.origin.y.as_f32();
            let button_right = button_left + button.size.width.as_f32();
            let button_bottom = button_top + button.size.height.as_f32();
            let content_left = button_left + percent_button_padding_x;
            let content_right = button_right - percent_button_padding_x;
            let content_width = content_right - content_left;
            let label_left = text_bounds.origin.x.as_f32();
            let label_top = text_bounds.origin.y.as_f32();
            let label_right = label_left + text_bounds.size.width.as_f32();
            let label_bottom = label_top + text_bounds.size.height.as_f32();
            let label_width = text_bounds.size.width.as_f32();
            let label_height = text_bounds.size.height.as_f32();
            if label_width <= 0.0
                || label_height <= 0.0
                || label_left < content_left - 0.5
                || label_right > content_right + 0.5
                || label_top < button_top - 0.5
                || label_bottom > button_bottom + 0.5
            {
                return Err(format!(
                    "{label} percent button {index} label {text:?} bounds {label_left:.1}..={label_right:.1} x {label_top:.1}..={label_bottom:.1} escaped content area {content_left:.1}..={content_right:.1} x {button_top:.1}..={button_bottom:.1}"
                ));
            }
            if label_width >= content_width - 0.5 {
                return Err(format!(
                    "{label} percent button {index} label {text:?} width {label_width:.1}px filled or exceeded content width {content_width:.1}px and could not be proven unclipped"
                ));
            }
            if label_height >= button.size.height.as_f32() - 0.5 {
                return Err(format!(
                    "{label} percent button {index} label {text:?} height {label_height:.1}px filled button height {:.1}px and could not be proven single-line",
                    button.size.height.as_f32()
                ));
            }
        }
        let percent_group_bounds = percent_group_bounds
            .ok_or_else(|| format!("{label} did not expose percent button group bounds"))?;
        require_bounds_contained(
            panel_bounds,
            percent_group_bounds,
            &format!("{label} percent group"),
        )?;
        if (percent_group_bounds.origin.x.as_f32() - param_control_bounds[0].origin.x.as_f32())
            .abs()
            > 1.0
        {
            return Err(format!(
                "{label} percent group left {:.1} did not align with control column left {:.1}",
                percent_group_bounds.origin.x.as_f32(),
                param_control_bounds[0].origin.x.as_f32()
            ));
        }
        let control_column_width = param_control_bounds[0].size.width.as_f32();
        if percent_group_bounds.size.width.as_f32() > control_column_width * 0.6 + 0.5 {
            return Err(format!(
                "{label} percent group width {:.1}px exceeded 60% of control column {:.1}px",
                percent_group_bounds.size.width.as_f32(),
                control_column_width
            ));
        }
        if let Some(first) = sorted_percent_buttons.first()
            && (first.origin.x.as_f32() - percent_group_bounds.origin.x.as_f32()).abs() > 1.0
        {
            return Err(format!(
                "{label} first percent button left {:.1} did not align with compact group left {:.1}",
                first.origin.x.as_f32(),
                percent_group_bounds.origin.x.as_f32()
            ));
        }

        let price_left = price_bounds.origin.x.as_f32();
        let price_right = price_left + price_bounds.size.width.as_f32();
        if price_bounds.size.width.as_f32() <= 0.0
            || price_bounds.size.height.as_f32() <= 0.0
            || price_left < panel_left - 0.5
            || price_right > panel_right + 0.5
            || price_bounds.origin.y.as_f32() < panel_top - 0.5
            || price_bounds.origin.y.as_f32() + price_bounds.size.height.as_f32()
                > panel_bottom + 0.5
        {
            return Err(format!(
                "{label} price input bounds {price_left:.1}..={price_right:.1} escaped panel"
            ));
        }
        for (index, bounds) in std::iter::once(order_type_trigger)
            .chain(percent_buttons.iter().copied())
            .enumerate()
        {
            let left = bounds.origin.x.as_f32();
            let right = left + bounds.size.width.as_f32();
            if bounds.size.width.as_f32() <= 0.0
                || bounds.size.height.as_f32() <= 0.0
                || left < panel_left - 0.5
                || right > panel_right + 0.5
            {
                return Err(format!(
                    "{label} control {index} bounds {left:.1}..={right:.1} escaped trade panel {panel_left:.1}..={panel_right:.1}"
                ));
            }
        }

        // 行情就绪时为基础 7 项信息；未就绪/异常时整行替换为 1 项「暂不可下单」提示。
        if !matches!(row_children[5].len(), 7 | 1) {
            return Err(format!(
                "{label} rendered {} info row children instead of 7 (enabled: 可用余额/可买数量/预估手续费/当前仓位/订单价值/只减仓/止盈止损) or 1 (disabled 提示)",
                row_children[5].len()
            ));
        }

        let buy =
            side_buttons[0].ok_or_else(|| format!("{label} did not expose left buy button"))?;
        let sell =
            side_buttons[1].ok_or_else(|| format!("{label} did not expose right sell button"))?;
        let buy_left = buy.origin.x.as_f32();
        let buy_top = buy.origin.y.as_f32();
        let buy_right = buy_left + buy.size.width.as_f32();
        let buy_bottom = buy_top + buy.size.height.as_f32();
        let sell_left = sell.origin.x.as_f32();
        let sell_top = sell.origin.y.as_f32();
        let sell_right = sell_left + sell.size.width.as_f32();
        let sell_bottom = sell_top + sell.size.height.as_f32();
        if buy_left < panel_left - 0.5
            || sell_right > panel_right + 0.5
            || buy_top < panel_top - 0.5
            || buy_bottom > panel_bottom + 0.5
            || sell_top < panel_top - 0.5
            || sell_bottom > panel_bottom + 0.5
        {
            return Err(format!("{label} side buttons escaped panel bounds"));
        }
        if buy_left >= sell_left || buy_right > sell_left + 0.5 {
            return Err(format!(
                "{label} buy button {buy_left:.1}..={buy_right:.1} was not left of sell button {sell_left:.1}..={sell_right:.1}"
            ));
        }
        if (buy_top - sell_top).abs() > 1.0 || (buy_bottom - sell_bottom).abs() > 1.0 {
            return Err(format!(
                "{label} side buttons were not aligned horizontally"
            ));
        }
        let button_height = buy.size.height.as_f32().min(sell.size.height.as_f32());
        if button_height < 36.0 - 0.5 {
            return Err(format!(
                "{label} side buttons height {button_height:.1}px was below the restored 36px compactness target"
            ));
        }
        if row_bounds[5].size.height.as_f32() < 14.0 - 0.5 {
            return Err(format!(
                "{label} info row height {:.1}px was below the restored 14px compactness target",
                row_bounds[5].size.height.as_f32()
            ));
        }
        let button_width = buy.size.width.as_f32().min(sell.size.width.as_f32());
        if button_width < panel_bounds.size.width.as_f32() * 0.4 {
            return Err(format!(
                "{label} side button width {button_width:.1}px was less than 40% of panel width {:.1}px",
                panel_bounds.size.width.as_f32()
            ));
        }
        if (buy.size.width.as_f32() - sell.size.width.as_f32()).abs() > 1.0 {
            return Err(format!(
                "{label} side buttons were not equal width ({:.1}px vs {:.1}px)",
                buy.size.width.as_f32(),
                sell.size.width.as_f32()
            ));
        }
        require_bounds_contained(row_bounds[4], buy, &format!("{label} buy button"))?;
        require_bounds_contained(row_bounds[4], sell, &format!("{label} sell button"))?;
        Ok(())
    }

    fn require_stacked_order(
        workspace: Bounds<gpui_kit::Pixels>,
        trade_panel: Bounds<gpui_kit::Pixels>,
        bottom_panel: Bounds<gpui_kit::Pixels>,
        label: &str,
    ) -> Result<(), String> {
        let workspace_bottom = workspace.origin.y.as_f32() + workspace.size.height.as_f32();
        let trade_top = trade_panel.origin.y.as_f32();
        let trade_bottom = trade_top + trade_panel.size.height.as_f32();
        let bottom_top = bottom_panel.origin.y.as_f32();
        if trade_top < workspace_bottom - 0.5 {
            return Err(format!(
                "{label} trade panel top {trade_top:.1} overlapped workspace bottom {workspace_bottom:.1}"
            ));
        }
        if bottom_top < trade_bottom - 0.5 {
            return Err(format!(
                "{label} bottom panel top {bottom_top:.1} overlapped trade panel bottom {trade_bottom:.1}"
            ));
        }
        let workspace_left = workspace.origin.x.as_f32();
        let workspace_right = workspace_left + workspace.size.width.as_f32();
        let trade_left = trade_panel.origin.x.as_f32();
        let trade_right = trade_left + trade_panel.size.width.as_f32();
        // 宽屏下单区限制最大内容宽度（TRADE_PANEL_MAX_WIDTH），窄屏仍与工作区等宽对齐。
        let expected_trade_right = (workspace_left + TRADE_PANEL_MAX_WIDTH).min(workspace_right);
        if (trade_left - workspace_left).abs() > 2.5
            || (trade_right - expected_trade_right).abs() > 2.5
        {
            return Err(format!(
                "{label} trade panel x span {trade_left:.1}..={trade_right:.1} did not match expected {workspace_left:.1}..={expected_trade_right:.1} (workspace right {workspace_right:.1})"
            ));
        }
        Ok(())
    }

    fn require_order_book_rows_fit(
        panel: &Entity<MarketPanel>,
        cx: &AsyncApp,
        workspace_height: f32,
        label: &str,
    ) -> Result<(), String> {
        let (
            panel_bounds,
            rows,
            price_row_bounds,
            price_text_bounds,
            spread_bounds,
            price_font_size,
            level_font_sizes,
            spread_font_size,
            price_text,
            spread_text,
        ) = panel.read_with(cx, |panel, _| {
            let probe = panel.chart_layout_probe.borrow();
            (
                probe.order_book_bounds,
                probe.order_book_rows.clone(),
                probe.order_book_price_row_bounds,
                probe.order_book_price_text_bounds,
                probe.order_book_spread_bounds,
                probe.order_book_price_font_size,
                probe.order_book_level_font_sizes.clone(),
                probe.order_book_spread_font_size,
                probe.order_book_price_text.clone(),
                probe.order_book_spread_text.clone(),
            )
        });
        let panel_bounds =
            panel_bounds.ok_or_else(|| format!("{label} did not expose order book bounds"))?;
        let expected_levels = order_book_visible_levels(workspace_height);
        if expected_levels == 0 || expected_levels > ORDER_BOOK_MAX_VISIBLE_LEVELS {
            return Err(format!(
                "{label} computed invalid visible order book levels {expected_levels} for workspace {workspace_height:.1}px"
            ));
        }
        let expected_rows = expected_levels * 2;
        if rows.len() != expected_rows {
            return Err(format!(
                "{label} rendered {} order book rows instead of {expected_rows} ({expected_levels} levels per side)",
                rows.len()
            ));
        }
        let panel_left = panel_bounds.origin.x.as_f32();
        let panel_top = panel_bounds.origin.y.as_f32();
        let panel_right = panel_left + panel_bounds.size.width.as_f32();
        let panel_bottom = panel_top + panel_bounds.size.height.as_f32();
        for (index, row) in rows.iter().copied().enumerate() {
            let left = row.origin.x.as_f32();
            let top = row.origin.y.as_f32();
            let right = left + row.size.width.as_f32();
            let bottom = top + row.size.height.as_f32();
            if row.size.width.as_f32() <= 0.0
                || (row.size.height.as_f32() - 17.0).abs() > 0.5
                || left < panel_left - 0.5
                || right > panel_right + 0.5
                || top < panel_top - 0.5
                || bottom > panel_bottom + 0.5
            {
                return Err(format!(
                    "{label} order book row {index} bounds {left:.1}..={right:.1} x {top:.1}..={bottom:.1} was clipped or compressed inside panel {panel_left:.1}..={panel_right:.1} x {panel_top:.1}..={panel_bottom:.1}"
                ));
            }
        }

        let price_row = price_row_bounds
            .ok_or_else(|| format!("{label} did not expose centered order book price row"))?;
        require_bounds_contained(panel_bounds, price_row, &format!("{label} price row"))?;
        let price_row_height = price_row.size.height.as_f32();
        if !(36.0..=ORDER_BOOK_PRICE_ROW_HEIGHT + 0.5).contains(&price_row_height) {
            return Err(format!(
                "{label} order book price row height {price_row_height:.1}px was outside 36px..={ORDER_BOOK_PRICE_ROW_HEIGHT:.1}px"
            ));
        }
        let price_row_top = price_row.origin.y.as_f32();
        let price_row_bottom = price_row_top + price_row.size.height.as_f32();
        for (index, row) in rows.iter().copied().enumerate() {
            let top = row.origin.y.as_f32();
            let bottom = top + row.size.height.as_f32();
            if index < expected_levels {
                if bottom > price_row_top + 0.5 {
                    return Err(format!(
                        "{label} ask row {index} bottom {bottom:.1} overlapped price row top {price_row_top:.1}"
                    ));
                }
            } else if top < price_row_bottom - 0.5 {
                return Err(format!(
                    "{label} bid row {} top {top:.1} overlapped price row bottom {price_row_bottom:.1}",
                    index - expected_levels
                ));
            }
        }

        let expected_level_texts = expected_rows * 3;
        if level_font_sizes.len() != expected_level_texts {
            return Err(format!(
                "{label} order book recorded {} rendered level font sizes instead of {expected_level_texts}",
                level_font_sizes.len()
            ));
        }
        let min_level_font = level_font_sizes
            .iter()
            .copied()
            .fold(f32::INFINITY, f32::min);
        let max_level_font = level_font_sizes.iter().copied().fold(0.0_f32, f32::max);
        if price_font_size < 20.0
            || price_font_size <= 18.0
            || price_font_size <= min_level_font
            || price_font_size <= max_level_font
            || price_font_size <= spread_font_size
        {
            return Err(format!(
                "{label} order book price font {price_font_size:.1}px was not clearly larger than legacy text_lg 18px, levels {min_level_font:.1}..={max_level_font:.1}px and spread {spread_font_size:.1}px"
            ));
        }
        if (price_font_size - ORDER_BOOK_PRICE_FONT_SIZE).abs() > 0.01
            || level_font_sizes
                .iter()
                .any(|size| (*size - ORDER_BOOK_LEVEL_FONT_SIZE).abs() > 0.01)
            || (spread_font_size - ORDER_BOOK_SPREAD_FONT_SIZE).abs() > 0.01
        {
            return Err(format!(
                "{label} order book rendered font probes ({price_font_size:.1}/{min_level_font:.1}..={max_level_font:.1}/{spread_font_size:.1}) did not match theme constants"
            ));
        }
        let price_text_bounds =
            price_text_bounds.ok_or_else(|| format!("{label} did not expose price text bounds"))?;
        require_bounds_contained(price_row, price_text_bounds, &format!("{label} price text"))?;
        if price_text_bounds.size.height.as_f32() > ORDER_BOOK_PRICE_FONT_SIZE + 2.0 {
            return Err(format!(
                "{label} order book price text line height {:.1}px exceeded font size {ORDER_BOOK_PRICE_FONT_SIZE:.1}px plus tolerance",
                price_text_bounds.size.height.as_f32()
            ));
        }
        let spread_bounds =
            spread_bounds.ok_or_else(|| format!("{label} did not expose spread bounds"))?;
        require_bounds_contained(price_row, spread_bounds, &format!("{label} spread"))?;
        if spread_bounds.size.height.as_f32() > ORDER_BOOK_SPREAD_FONT_SIZE + 2.0 {
            return Err(format!(
                "{label} order book spread text line height {:.1}px exceeded font size {ORDER_BOOK_SPREAD_FONT_SIZE:.1}px plus tolerance",
                spread_bounds.size.height.as_f32()
            ));
        }
        let price_text = price_text.unwrap_or_default();
        let spread_text = spread_text.unwrap_or_default();
        if price_text.contains("NaN") || spread_text.contains("NaN") {
            return Err(format!(
                "{label} order book price row rendered NaN: price={price_text:?} spread={spread_text:?}"
            ));
        }
        if !spread_text.is_empty() {
            if spread_bounds.size.width.as_f32() <= 0.0 {
                return Err(format!("{label} order book spread had empty bounds"));
            }
            let price_right =
                price_text_bounds.origin.x.as_f32() + price_text_bounds.size.width.as_f32();
            if price_right > spread_bounds.origin.x.as_f32() + 0.5 {
                return Err(format!(
                    "{label} price text right {price_right:.1} overlapped spread left {:.1}",
                    spread_bounds.origin.x.as_f32()
                ));
            }
        }
        Ok(())
    }

    fn require_ticker_bar_layout(
        panel: &Entity<MarketPanel>,
        cx: &AsyncApp,
        label: &str,
        expected_children: usize,
        expect_latest: bool,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Result<(), String> {
        let (bar, children, stat_sizes, latest_bounds, latest_text) =
            panel.read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (
                    probe.ticker_bar_bounds,
                    probe.ticker_bar_children.clone(),
                    probe.ticker_stat_font_sizes.clone(),
                    probe.ticker_latest_price_bounds,
                    probe.ticker_latest_price_text.clone(),
                )
            });
        let bar = bar.ok_or_else(|| {
            format!(
                "{label} ticker bar did not paint bounds at {viewport_width:.0}x{viewport_height:.0}"
            )
        })?;
        if children.len() != expected_children {
            return Err(format!(
                "{label} ticker bar rendered {} children instead of {expected_children}",
                children.len()
            ));
        }
        if stat_sizes.is_empty() {
            return Err(format!("{label} ticker bar did not record stat font sizes"));
        }
        let latest_size = stat_sizes
            .iter()
            .find(|(name, _)| name == "最新价")
            .map(|(_, size)| *size);
        if expect_latest {
            let latest_size = latest_size.ok_or_else(|| {
                format!("{label} ticker bar did not record rendered latest price font size")
            })?;
            if latest_size < 20.0 {
                return Err(format!(
                    "{label} ticker latest price font {latest_size:.1}px was smaller than 20px"
                ));
            }
            let max_other = stat_sizes
                .iter()
                .filter(|(name, _)| name != "最新价")
                .map(|(_, size)| *size)
                .fold(0.0_f32, f32::max);
            if max_other > 0.0 && latest_size < max_other * 1.5 - 0.01 {
                return Err(format!(
                    "{label} ticker latest price font {latest_size:.1}px was less than 1.5x other value font {max_other:.1}px"
                ));
            }
            let other_sizes: Vec<(String, f32)> = stat_sizes
                .iter()
                .filter(|(name, _)| name != "最新价")
                .cloned()
                .collect();
            if (latest_size - TICKER_LATEST_PRICE_FONT_SIZE).abs() > 0.01
                || other_sizes.iter().any(|(name, size)| {
                    !matches!(name.as_str(), "24h 涨跌" | "更新于")
                        || (*size - TICKER_OTHER_VALUE_FONT_SIZE).abs() > 0.01
                })
            {
                return Err(format!(
                    "{label} ticker rendered font probes did not match constants: {stat_sizes:?}"
                ));
            }
            let latest_bounds = latest_bounds
                .ok_or_else(|| format!("{label} ticker latest price did not paint bounds"))?;
            require_inside(bar, latest_bounds, &format!("{label} ticker latest price"))?;
            if (latest_bounds.size.width.as_f32() - TICKER_LATEST_PRICE_WIDTH).abs() > 1.0 {
                return Err(format!(
                    "{label} ticker latest price slot width {:.1}px did not match {TICKER_LATEST_PRICE_WIDTH:.1}px",
                    latest_bounds.size.width.as_f32()
                ));
            }
            if latest_bounds.size.height.as_f32() > 58.0 {
                return Err(format!(
                    "{label} ticker latest price wrapped to {:.1}px height",
                    latest_bounds.size.height.as_f32()
                ));
            }
            if latest_text.as_deref().is_none_or(str::is_empty) {
                return Err(format!("{label} ticker latest price text was empty"));
            }
        } else {
            if latest_size.is_some() || latest_bounds.is_some() || latest_text.is_some() {
                return Err(format!(
                    "{label} ticker loading state unexpectedly exposed latest price probe: size={latest_size:?} bounds={latest_bounds:?} text={latest_text:?}"
                ));
            }
            if stat_sizes.len() != 1
                || stat_sizes.iter().any(|(name, size)| {
                    name != "状态" || (*size - TICKER_OTHER_VALUE_FONT_SIZE).abs() > 0.01
                })
            {
                return Err(format!(
                    "{label} ticker loading state recorded unexpected rendered stat fonts: {stat_sizes:?}"
                ));
            }
        }
        let left = bar.origin.x.as_f32();
        let top = bar.origin.y.as_f32();
        let right = left + bar.size.width.as_f32();
        let bottom = top + bar.size.height.as_f32();
        if bar.size.width.as_f32() <= 0.0
            || bar.size.height.as_f32() <= 0.0
            || left < 15.5
            || right > viewport_width - 15.5
            || top < 0.0
            || bottom > viewport_height + 0.5
        {
            return Err(format!(
                "{label} ticker bar {left:.1}..={right:.1} x {top:.1}..={bottom:.1} escaped {viewport_width:.0}x{viewport_height:.0} panel bounds"
            ));
        }
        let mut previous_right = f32::NEG_INFINITY;
        for (index, child) in children.iter().copied().enumerate() {
            let child_left = child.origin.x.as_f32();
            let child_top = child.origin.y.as_f32();
            let child_right = child_left + child.size.width.as_f32();
            let child_bottom = child_top + child.size.height.as_f32();
            if child.size.width.as_f32() <= 0.0
                || child_left < previous_right - 0.5
                || child_left < left - 0.5
                || child_right > right + 0.5
                || child_top < top - 0.5
                || child_bottom > bottom + 0.5
            {
                return Err(format!(
                    "{label} ticker bar child {index} {child_left:.1}..={child_right:.1} x {child_top:.1}..={child_bottom:.1} overlapped or escaped ticker bar {left:.1}..={right:.1} x {top:.1}..={bottom:.1} at {viewport_width:.0}x{viewport_height:.0}"
                ));
            }
            previous_right = child_right;
        }
        Ok(())
    }

    async fn verify_horizontal_paint_widths(
        window: AnyWindowHandle,
        panel: &Entity<MarketPanel>,
        cx: &mut AsyncApp,
        label: &str,
        expect_indicators: bool,
    ) -> Result<(), String> {
        paint_probe::reset();
        draw_frame(window, panel, cx)?;
        let paints = paint_probe::take();
        let header_width = panel.read_with(cx, |panel, _| {
            panel
                .chart_layout_probe
                .borrow()
                .header_bounds
                .map(|bounds| bounds.size.width.as_f32())
        });
        let header_width =
            header_width.ok_or_else(|| format!("{label} did not expose measured header bounds"))?;
        let expected_plot_width = chart_plot_width(header_width)
            .ok_or_else(|| format!("{label} header width {header_width:.1}px was invalid"))?;
        let grid_count = paints
            .iter()
            .filter(|(kind, _)| *kind == HorizontalPaintKind::Grid)
            .count();
        let rsi_count = paints
            .iter()
            .filter(|(kind, _)| *kind == HorizontalPaintKind::RsiReference)
            .count();
        let expected_grid = if expect_indicators { 4 } else { 2 };
        let expected_rsi = if expect_indicators { 2 } else { 0 };
        if grid_count != expected_grid || rsi_count != expected_rsi {
            return Err(format!(
                "{label} painted unexpected horizontal line counts: grid={grid_count}, rsi={rsi_count}, expected grid={expected_grid}, rsi={expected_rsi}"
            ));
        }
        if let Some((_, width)) = paints
            .iter()
            .find(|(_, width)| (*width - expected_plot_width).abs() > 0.5)
        {
            return Err(format!(
                "{label} painted horizontal line width {width:.1}px instead of plot width {expected_plot_width:.1}px"
            ));
        }
        Ok(())
    }

    async fn run_full_app_min_width_check(cx: &mut AsyncApp) -> Result<(), String> {
        let (window, app) = open_trade_app_window(cx, 960.0, 760.0).await?;
        app.update(cx, |app, cx| {
            app.page = Page::Market;
            app.market_tab = MarketTab::Spot;
            app.market.update(cx, |panel, cx| {
                install_public_gateway(panel);
                panel.ticker = Some(sample_ticker());
                panel.ticker_error = None;
                panel.order_book = Some(sample_order_book());
                panel.order_book_error = None;
                panel.sync_trade_price_from_market(cx);
                for state in &mut panel.klines {
                    state.series = Some(sample_series(state.interval, 40, false));
                    state.error = None;
                }
                panel.chart_tab = super::ChartTab::Intraday;
                panel.hovered_kline = None;
                cx.notify();
            });
            cx.notify();
        });
        for _ in 0..2 {
            app.update(cx, |_, cx| cx.notify());
            draw_window_frame(window, cx)?;
        }

        let market = app.read_with(cx, |app, _| app.market.clone());
        require_ticker_bar_layout(&market, cx, "ready", 6, true, 960.0, 760.0)?;
        let (header, period_tabs, symbol_tabs) = market.read_with(cx, |panel, _| {
            let probe = panel.chart_layout_probe.borrow();
            (
                probe.header_bounds,
                probe.period_tabs.clone(),
                probe.symbol_tabs.clone(),
            )
        });
        let header = header.ok_or("trade app did not measure chart header bounds")?;
        if period_tabs.len() != 7 {
            return Err(format!(
                "trade app rendered {} period buttons at 960px instead of 7",
                period_tabs.len()
            ));
        }
        let mut previous_right = f32::NEG_INFINITY;
        for (index, bounds) in period_tabs.iter().copied().enumerate() {
            require_inside(header, bounds, &format!("period button {index}"))?;
            let left = bounds.origin.x.as_f32();
            if left < previous_right - 0.5 {
                return Err(format!(
                    "period button {index} overlapped the previous button at 960px"
                ));
            }
            previous_right = left + bounds.size.width.as_f32();
        }
        let (
            indicator_bounds,
            workspace_bounds,
            order_book_bounds,
            trade_panel_bounds,
            bottom_panel_bounds,
        ) = market.read_with(cx, |panel, _| {
            let probe = panel.chart_layout_probe.borrow();
            (
                probe.indicator_button_bounds,
                probe.workspace_bounds,
                probe.order_book_bounds,
                probe.trade_panel_bounds,
                probe.bottom_panel_bounds,
            )
        });
        let indicator_bounds =
            indicator_bounds.ok_or("trade app did not expose indicator button bounds at 960px")?;
        require_chart_toolbar(
            header,
            &symbol_tabs,
            2,
            &period_tabs,
            Some(indicator_bounds),
            "960px chart header",
        )?;
        let workspace_bounds =
            workspace_bounds.ok_or("trade app did not expose chart workspace bounds at 960px")?;
        require_bounds_inside_window(workspace_bounds, 960.0, 760.0, "narrow workspace")?;
        let order_book_bounds =
            order_book_bounds.ok_or("trade app did not expose order book bounds at 960px")?;
        require_bounds_inside_window(order_book_bounds, 960.0, 760.0, "narrow order book")?;
        if (order_book_bounds.size.height.as_f32() - workspace_bounds.size.height.as_f32()).abs()
            > 2.5
        {
            return Err(format!(
                "order book height {:.1}px did not match workspace height {:.1}px at 960px",
                order_book_bounds.size.height.as_f32(),
                workspace_bounds.size.height.as_f32()
            ));
        }
        let expected_narrow_workspace = market_workspace_height(760.0, false);
        if (workspace_bounds.size.height.as_f32() - expected_narrow_workspace).abs() > 0.5 {
            return Err(format!(
                "workspace height {:.1}px did not match expected {expected_narrow_workspace:.1}px at 960x760",
                workspace_bounds.size.height.as_f32()
            ));
        }
        let trade_panel_bounds =
            trade_panel_bounds.ok_or("trade app did not render trade panel at 960px")?;
        require_bounds_inside_window(trade_panel_bounds, 960.0, 760.0, "narrow trade panel")?;
        require_trade_panel_controls(&market, cx, trade_panel_bounds, "960px trade panel")?;

        // 最小窗口下展开订单类型下拉：弹出选项须可见、位于窗口内，并可用鼠标点击切换。
        let center = |bounds: Bounds<gpui_kit::Pixels>| {
            point(
                px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0),
                px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0),
            )
        };
        let read_order_type_options = |market: &Entity<MarketPanel>, cx: &AsyncApp| {
            market.read_with(cx, |panel, _| {
                panel
                    .chart_layout_probe
                    .borrow()
                    .trade_order_type_options
                    .clone()
            })
        };
        let option_bounds = |options: &[(String, Bounds<gpui_kit::Pixels>)], label: &str| {
            options
                .iter()
                .find(|(existing, _)| existing == label)
                .map(|(_, bounds)| *bounds)
                .ok_or_else(|| {
                    format!("order type dropdown did not expose {label:?} option bounds")
                })
        };
        let order_type_trigger = market.read_with(cx, |panel, _| {
            panel.chart_layout_probe.borrow().trade_order_type_trigger
        });
        let order_type_trigger =
            order_type_trigger.ok_or("960px trade panel did not expose order type trigger")?;
        click_at(window, center(order_type_trigger), cx)?;
        draw_frame(window, &market, cx)?;
        draw_frame(window, &market, cx)?;
        let options = read_order_type_options(&market, cx);
        let limit_option = option_bounds(&options, "限价单")?;
        let market_option = option_bounds(&options, "市价单")?;
        for (option_label, bounds) in [("限价单", limit_option), ("市价单", market_option)] {
            if bounds.size.width.as_f32() <= 0.0 || bounds.size.height.as_f32() <= 0.0 {
                return Err(format!(
                    "order type option {option_label:?} had empty bounds {bounds:?}"
                ));
            }
            require_bounds_inside_window(
                bounds,
                960.0,
                760.0,
                &format!("order type option {option_label}"),
            )?;
        }
        if market_option.origin.y.as_f32() <= limit_option.origin.y.as_f32() {
            return Err(format!(
                "order type dropdown options were not stacked in order: limit={limit_option:?} market={market_option:?}"
            ));
        }
        click_at(window, center(market_option), cx)?;
        draw_frame(window, &market, cx)?;
        draw_frame(window, &market, cx)?;
        let (selected_type, selected_price) = market.read_with(cx, |panel, cx| {
            (
                panel.trade_order_type,
                panel.trade_price.read(cx).value().to_string(),
            )
        });
        if selected_type != TradeOrderType::Market || selected_price != "市价" {
            return Err(format!(
                "clicking 市价单 option did not select Market: type={selected_type:?} price={selected_price:?}"
            ));
        }

        // 再次展开并用鼠标点回限价单，恢复默认买一价，避免影响后续布局断言。
        let order_type_trigger = market.read_with(cx, |panel, _| {
            panel.chart_layout_probe.borrow().trade_order_type_trigger
        });
        let order_type_trigger = order_type_trigger
            .ok_or("960px trade panel lost order type trigger after selection")?;
        click_at(window, center(order_type_trigger), cx)?;
        draw_frame(window, &market, cx)?;
        draw_frame(window, &market, cx)?;
        let options = read_order_type_options(&market, cx);
        let limit_option = option_bounds(&options, "限价单")?;
        require_bounds_inside_window(
            limit_option,
            960.0,
            760.0,
            "reopened order type option 限价单",
        )?;
        click_at(window, center(limit_option), cx)?;
        draw_frame(window, &market, cx)?;
        draw_frame(window, &market, cx)?;
        let (restored_type, restored_price) = market.read_with(cx, |panel, cx| {
            (
                panel.trade_order_type,
                panel.trade_price.read(cx).value().to_string(),
            )
        });
        if restored_type != TradeOrderType::Limit || restored_price != "44300.00" {
            return Err(format!(
                "clicking 限价单 option did not restore Limit bid: type={restored_type:?} price={restored_price:?}"
            ));
        }
        let bottom_panel_bounds =
            bottom_panel_bounds.ok_or("trade app did not expose bottom panel bounds at 960px")?;
        require_bounds_inside_window(bottom_panel_bounds, 960.0, 760.0, "narrow bottom panel")?;
        if bottom_panel_bounds.size.height.as_f32() < MARKET_BOTTOM_PANEL_MIN_HEIGHT - 0.5 {
            return Err(format!(
                "narrow bottom panel height {:.1}px left too little room for tabs and list rows at 960x760",
                bottom_panel_bounds.size.height.as_f32()
            ));
        }
        require_stacked_order(
            workspace_bounds,
            trade_panel_bounds,
            bottom_panel_bounds,
            "960x760 ready layout",
        )?;
        require_order_book_rows_fit(
            &market,
            cx,
            expected_narrow_workspace,
            "960x760 ready layout",
        )?;

        // 最小窗口开启指标副图：主图布局仍有效且不落入“窗口高度不足”占位，工作区总高度不变。
        let indicator_center = point(
            px(indicator_bounds.origin.x.as_f32() + indicator_bounds.size.width.as_f32() / 2.0),
            px(indicator_bounds.origin.y.as_f32() + indicator_bounds.size.height.as_f32() / 2.0),
        );
        market.update(cx, |panel, _| {
            panel.chart_plot.set(Default::default());
        });
        click_at(window, indicator_center, cx)?;
        draw_frame(window, &market, cx)?;
        let (
            narrow_show_indicators,
            narrow_indicators_body,
            narrow_plot_rendered,
            narrow_workspace_after,
        ) = market.read_with(cx, |panel, _| {
            let probe = panel.chart_layout_probe.borrow();
            (
                panel.show_indicators,
                panel.chart_body_height.get(),
                !panel.chart_plot.get().is_unset(),
                probe
                    .workspace_bounds
                    .map(|bounds| bounds.size.height.as_f32()),
            )
        });
        if !narrow_show_indicators {
            return Err("clicking indicator button at 960x760 did not enable MACD/RSI".to_owned());
        }
        let narrow_indicators_body =
            require_chart_body(narrow_indicators_body, "960x760 indicators enabled")?;
        let expected_narrow_body = expected_body_for(760.0, false);
        if (narrow_indicators_body - expected_narrow_body).abs() > 0.5 {
            return Err(format!(
                "960x760 indicators-on chart body {narrow_indicators_body:.1}px did not match expected {expected_narrow_body:.1}px"
            ));
        }
        if chart_layout_with_indicators(narrow_indicators_body, true).is_none() {
            return Err(format!(
                "960x760 indicators-on chart body {narrow_indicators_body:.1}px triggered insufficient-height placeholder"
            ));
        }
        if !narrow_plot_rendered {
            return Err(
                "960x760 indicators-on chart rendered the insufficient-height placeholder instead of a chart canvas"
                    .to_owned(),
            );
        }
        if narrow_workspace_after
            .is_none_or(|height| (height - expected_narrow_workspace).abs() > 0.5)
        {
            return Err(format!(
                "960x760 indicators toggle changed workspace height to {narrow_workspace_after:?} instead of {expected_narrow_workspace:.1}px"
            ));
        }
        // 恢复关闭指标，后续周期/字段断言保持默认状态。
        click_at(window, indicator_center, cx)?;
        draw_frame(window, &market, cx)?;
        if market.read_with(cx, |panel, _| panel.show_indicators) {
            return Err(
                "clicking indicator button again at 960x760 did not hide MACD/RSI".to_owned(),
            );
        }

        let expected_tabs = [
            super::ChartTab::Intraday,
            super::ChartTab::Kline(KlineInterval::OneMinute),
            super::ChartTab::Kline(KlineInterval::FiveMinutes),
            super::ChartTab::Kline(KlineInterval::FifteenMinutes),
            super::ChartTab::Kline(KlineInterval::OneHour),
            super::ChartTab::Kline(KlineInterval::FourHours),
            super::ChartTab::Kline(KlineInterval::OneDay),
        ];
        for (index, expected) in expected_tabs.into_iter().enumerate() {
            let bounds = period_tabs[index];
            let center = point(
                px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0),
                px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0),
            );
            click_at(window, center, cx)?;
            draw_window_frame(window, cx)?;
            let actual = market.read_with(cx, |panel, _| panel.chart_tab);
            if actual != expected {
                return Err(format!(
                    "clicking period button {index} at 960px selected {actual:?} instead of {expected:?}"
                ));
            }
        }

        let (header, data_rows) = market.read_with(cx, |panel, _| {
            let probe = panel.chart_layout_probe.borrow();
            (probe.header_bounds, probe.data_rows.clone())
        });
        let header = header.ok_or("trade app did not expose hourly chart header bounds")?;
        if data_rows[0].len() != 4 || data_rows[1].len() != 2 {
            return Err(format!(
                "hourly header at 960px rendered rows with {} and {} children instead of 4 and 2",
                data_rows[0].len(),
                data_rows[1].len()
            ));
        }
        for (row_index, row) in data_rows.iter().enumerate() {
            let mut previous_right = f32::NEG_INFINITY;
            for (field_index, bounds) in row.iter().copied().enumerate() {
                require_inside(
                    header,
                    bounds,
                    &format!("hourly header row {row_index} field {field_index}"),
                )?;
                let left = bounds.origin.x.as_f32();
                if left < previous_right - 0.5 {
                    return Err(format!(
                        "hourly header row {row_index} field {field_index} overlapped at 960px"
                    ));
                }
                previous_right = left + bounds.size.width.as_f32();
            }
        }

        // 信息栏 Loading 态：ticker 与订单簿均未就绪且无错误，960×760 下布局完整。
        market.update(cx, |panel, cx| {
            panel.ticker = None;
            panel.ticker_error = None;
            panel.order_book = None;
            panel.order_book_error = None;
            let mut probe = panel.chart_layout_probe.borrow_mut();
            probe.ticker_bar_bounds = None;
            probe.ticker_bar_children.clear();
            drop(probe);
            cx.notify();
        });
        for _ in 0..2 {
            app.update(cx, |_, cx| cx.notify());
            draw_window_frame(window, cx)?;
        }
        require_ticker_bar_layout(&market, cx, "loading", 4, false, 960.0, 760.0)?;
        {
            let (order_book_bounds, rows, price_row) = market.read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (
                    probe.order_book_bounds,
                    probe.order_book_rows.clone(),
                    probe.order_book_price_row_bounds,
                )
            });
            let order_book_bounds = order_book_bounds
                .ok_or("loading order book did not expose card bounds at 960x760")?;
            require_bounds_inside_window(
                order_book_bounds,
                960.0,
                760.0,
                "loading order book card",
            )?;
            if !rows.is_empty() || price_row.is_some() {
                return Err(format!(
                    "loading order book unexpectedly rendered rows={} price_row={price_row:?}",
                    rows.len()
                ));
            }
        }

        // 就绪态 4 位小数价格 + 空盘口：顶部行情条与订单簿当前价保持原始格式，
        // 价差为空字符串，无 NaN、错位或裁剪。
        app.update(cx, |app, cx| {
            app.market.update(cx, |panel, cx| {
                let mut ticker = sample_ticker();
                ticker.price = "464.7000".parse().expect("valid 4-decimal ticker price");
                panel.ticker = Some(ticker);
                panel.ticker_error = None;
                let mut book = sample_order_book();
                book.bids.clear();
                book.asks.clear();
                panel.order_book = Some(book);
                panel.order_book_error = None;
                panel.sync_trade_price_from_market(cx);
                cx.notify();
            });
            cx.notify();
        });
        for _ in 0..2 {
            app.update(cx, |_, cx| cx.notify());
            draw_window_frame(window, cx)?;
        }
        require_ticker_bar_layout(&market, cx, "ready 4-decimals", 6, true, 960.0, 760.0)?;
        let (latest_text, price_text, spread_text, price_row, rows, order_book_bounds) = market
            .read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (
                    probe.ticker_latest_price_text.clone(),
                    probe.order_book_price_text.clone(),
                    probe.order_book_spread_text.clone(),
                    probe.order_book_price_row_bounds,
                    probe.order_book_rows.clone(),
                    probe.order_book_bounds,
                )
            });
        if latest_text.as_deref() != Some("464.7000") {
            return Err(format!(
                "ticker latest price lost 4-decimal formatting: {latest_text:?}"
            ));
        }
        if price_text.as_deref() != Some("464.7000") {
            return Err(format!(
                "order book centered price lost 4-decimal formatting: {price_text:?}"
            ));
        }
        if spread_text.as_deref() != Some("") {
            return Err(format!(
                "empty order book spread should be empty string, got {spread_text:?}"
            ));
        }
        if !rows.is_empty() {
            return Err(format!(
                "empty order book rendered {} level rows",
                rows.len()
            ));
        }
        let order_book_bounds =
            order_book_bounds.ok_or("empty order book did not expose card bounds")?;
        require_bounds_inside_window(order_book_bounds, 960.0, 760.0, "empty order book card")?;
        let price_row = price_row.ok_or("empty order book did not render centered price row")?;
        require_bounds_contained(order_book_bounds, price_row, "empty order book price row")?;

        // 仅缺卖盘（asks 为空）时价差仍为空字符串，买盘行与当前价行仍完整位于卡片内。
        app.update(cx, |app, cx| {
            app.market.update(cx, |panel, cx| {
                let mut book = sample_order_book();
                book.asks.clear();
                panel.order_book = Some(book);
                cx.notify();
            });
            cx.notify();
        });
        for _ in 0..2 {
            app.update(cx, |_, cx| cx.notify());
            draw_window_frame(window, cx)?;
        }
        let (price_text, spread_text, price_row, rows, order_book_bounds) =
            market.read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (
                    probe.order_book_price_text.clone(),
                    probe.order_book_spread_text.clone(),
                    probe.order_book_price_row_bounds,
                    probe.order_book_rows.clone(),
                    probe.order_book_bounds,
                )
            });
        if price_text.as_deref() != Some("464.7000") || spread_text.as_deref() != Some("") {
            return Err(format!(
                "one-sided order book rendered unexpected price/spread: price={price_text:?} spread={spread_text:?}"
            ));
        }
        let order_book_bounds =
            order_book_bounds.ok_or("one-sided order book did not expose card bounds")?;
        let price_row = price_row.ok_or("one-sided order book did not render price row")?;
        require_bounds_contained(
            order_book_bounds,
            price_row,
            "one-sided order book price row",
        )?;
        if rows.len() != order_book_visible_levels(expected_narrow_workspace) {
            return Err(format!(
                "one-sided order book rendered {} bid rows instead of {}",
                rows.len(),
                order_book_visible_levels(expected_narrow_workspace)
            ));
        }
        for (index, row) in rows.iter().copied().enumerate() {
            require_bounds_contained(
                order_book_bounds,
                row,
                &format!("one-sided order book row {index}"),
            )?;
        }

        // 超长价格：顶部行情条在固定槽位截断且不挤出其他字段，订单簿当前价与价差仍不重叠。
        app.update(cx, |app, cx| {
            app.market.update(cx, |panel, cx| {
                let mut ticker = sample_ticker();
                ticker.price = "12345678901234567890.123456"
                    .parse()
                    .expect("valid oversized ticker price");
                panel.ticker = Some(ticker);
                panel.order_book = Some(sample_order_book());
                panel.order_book_error = None;
                panel.sync_trade_price_from_market(cx);
                cx.notify();
            });
            cx.notify();
        });
        for _ in 0..2 {
            app.update(cx, |_, cx| cx.notify());
            draw_window_frame(window, cx)?;
        }
        require_ticker_bar_layout(&market, cx, "oversized price", 6, true, 960.0, 760.0)?;
        require_order_book_rows_fit(
            &market,
            cx,
            expected_narrow_workspace,
            "oversized price order book",
        )?;

        // 真实最小窗口（960x760）完整 Spot 页面注入交易所错误：通知条可见，
        // 页面不产生纵向溢出，图表主体不落入“窗口高度不足”占位。
        let long_error =
            "行情源暂时不可用，请稍后重试（EXCHANGE_UNAVAILABLE）：这是一条用于验证截断的较长错误文案"
                .to_owned();
        app.update(cx, |app, cx| {
            app.market.update(cx, |panel, cx| {
                panel.ticker = None;
                panel.ticker_error = Some(long_error.clone());
                panel.klines[0].error = Some(long_error.clone());
                panel.order_book = None;
                panel.order_book_error = Some(long_error.clone());
                panel.dismissed_alert = None;
                panel.hovered_kline = None;
                let mut probe = panel.chart_layout_probe.borrow_mut();
                probe.alert_bounds = None;
                probe.alert_close_bounds = None;
                probe.ticker_bar_bounds = None;
                probe.ticker_bar_children.clear();
                probe.root_children.clear();
                drop(probe);
                cx.notify();
            });
            cx.notify();
        });
        for _ in 0..3 {
            app.update(cx, |_, cx| cx.notify());
            draw_window_frame(window, cx)?;
        }
        // 失败态现保留「更新于 —」列，与就绪态列结构一致（6 个子项）。
        require_ticker_bar_layout(&market, cx, "failed", 6, true, 960.0, 760.0)?;
        {
            let (order_book_bounds, rows, price_row) = market.read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (
                    probe.order_book_bounds,
                    probe.order_book_rows.clone(),
                    probe.order_book_price_row_bounds,
                )
            });
            let order_book_bounds =
                order_book_bounds.ok_or("failed order book did not expose card bounds")?;
            require_bounds_inside_window(
                order_book_bounds,
                960.0,
                760.0,
                "failed order book card",
            )?;
            if !rows.is_empty() || price_row.is_some() {
                return Err(format!(
                    "failed order book unexpectedly rendered rows={} price_row={price_row:?}",
                    rows.len()
                ));
            }
        }
        let (alert_bounds, close_bounds, body_bounds, app_body_height, root_children) = market
            .read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (
                    probe.alert_bounds,
                    probe.alert_close_bounds,
                    probe.body_bounds,
                    panel.chart_body_height.get(),
                    probe.root_children.clone(),
                )
            });
        let alert_bounds =
            alert_bounds.ok_or("trade app did not paint exchange alert banner at 960x760")?;
        let close_bounds =
            close_bounds.ok_or("trade app did not paint alert close button at 960x760")?;
        let alert_left = alert_bounds.origin.x.as_f32();
        let alert_top = alert_bounds.origin.y.as_f32();
        let alert_right = alert_left + alert_bounds.size.width.as_f32();
        let alert_bottom = alert_top + alert_bounds.size.height.as_f32();
        if alert_bounds.size.width.as_f32() <= 0.0
            || alert_bounds.size.height.as_f32() <= 0.0
            || alert_left < 15.5
            || alert_right > 944.5
            || alert_top < 0.0
            || alert_bottom > 760.5
        {
            return Err(format!(
                "trade app alert banner {alert_left:.1}..={alert_right:.1} x {alert_top:.1}..={alert_bottom:.1} escaped 960x760 panel bounds"
            ));
        }
        let close_left = close_bounds.origin.x.as_f32();
        let close_top = close_bounds.origin.y.as_f32();
        let close_right = close_left + close_bounds.size.width.as_f32();
        let close_bottom = close_top + close_bounds.size.height.as_f32();
        if close_bounds.size.width.as_f32() <= 0.0
            || close_bounds.size.height.as_f32() <= 0.0
            || close_left < alert_left - 0.5
            || close_right > alert_right + 0.5
            || close_top < alert_top - 0.5
            || close_bottom > alert_bottom + 0.5
        {
            return Err(format!(
                "trade app alert close button {close_left:.1}..={close_right:.1} x {close_top:.1}..={close_bottom:.1} escaped banner {alert_left:.1}..={alert_right:.1} x {alert_top:.1}..={alert_bottom:.1}"
            ));
        }
        let app_body_height = app_body_height
            .ok_or("trade app did not measure chart body height at 960x760 with alert banner")?;
        if chart_layout_with_indicators(app_body_height, true).is_none() {
            return Err(format!(
                "exchange alert at 960x760 pushed chart body to {app_body_height:.1}px and triggered insufficient-height placeholder"
            ));
        }
        let expected_alert_body = expected_body_for(760.0, true);
        if (app_body_height - expected_alert_body).abs() > 0.5 {
            return Err(format!(
                "exchange alert at 960x760 measured chart body {app_body_height:.1}px instead of {expected_alert_body:.1}px"
            ));
        }
        let body_bounds =
            body_bounds.ok_or("trade app did not expose chart body bounds at 960x760")?;
        let body_top = body_bounds.origin.y.as_f32();
        let body_bottom = body_top + body_bounds.size.height.as_f32();
        if body_bounds.size.height.as_f32() <= 0.0 || body_top < 0.0 || body_bottom > 760.5 {
            return Err(format!(
                "trade app chart body {body_top:.1}..={body_bottom:.1} overflowed 960x760 with alert banner"
            ));
        }
        if root_children.len() != 5 {
            return Err(format!(
                "trade app at 960x760 with alert banner rendered {} root children instead of 5",
                root_children.len()
            ));
        }
        let mut previous_bottom = f32::NEG_INFINITY;
        for (index, bounds) in root_children.iter().enumerate() {
            let left = bounds.origin.x.as_f32();
            let top = bounds.origin.y.as_f32();
            let right = left + bounds.size.width.as_f32();
            let bottom = top + bounds.size.height.as_f32();
            if left < -0.5 || top < -0.5 || right > 960.5 || bottom > 760.5 {
                return Err(format!(
                    "trade app market child {index} bounds {left:.1}..={right:.1} x {top:.1}..={bottom:.1} overflowed 960x760 with alert banner"
                ));
            }
            if top < previous_bottom - 0.5 {
                return Err(format!(
                    "trade app market child {index} top {top:.1} overlapped previous child bottom {previous_bottom:.1}"
                ));
            }
            previous_bottom = bottom;
        }
        let alert_bottom_panel_height = root_children
            .last()
            .map(|bounds| bounds.size.height.as_f32())
            .unwrap_or_default();
        if alert_bottom_panel_height < MARKET_BOTTOM_PANEL_MIN_HEIGHT - 0.5 {
            return Err(format!(
                "exchange alert at 960x760 shrank bottom panel to {alert_bottom_panel_height:.1}px, below the {MARKET_BOTTOM_PANEL_MIN_HEIGHT:.0}px budget (tab bar + one content row)"
            ));
        }

        // 底部多标签切换：仓位 / 当前委托 / 行情报价在 960×760 下均不溢出。
        app.update(cx, |app, cx| {
            app.market.update(cx, |panel, cx| {
                let gateway =
                    HttpGateway::new("http://127.0.0.1:3000".to_owned(), "test-token".to_owned())
                        .expect("valid test gateway");
                panel.gateway = Some(Arc::new(gateway));
                panel.status = PanelStatus::Ready;
                panel.positions = sample_positions();
                panel.positions_status = PanelStatus::Ready;
                panel.orders = sample_orders();
                panel.orders_status = PanelStatus::Ready;
                panel.bottom_tab = BottomTab::Positions;
                panel.chart_layout_probe.borrow_mut().root_children.clear();
                cx.notify();
            });
            cx.notify();
        });
        for (label, tab) in [
            ("positions", BottomTab::Positions),
            ("orders", BottomTab::Orders),
            ("quotes", BottomTab::Quotes),
        ] {
            app.update(cx, |app, cx| {
                app.market.update(cx, |panel, cx| {
                    panel.bottom_tab = tab;
                    panel.chart_layout_probe.borrow_mut().root_children.clear();
                    cx.notify();
                });
                cx.notify();
            });
            for _ in 0..2 {
                app.update(cx, |_, cx| cx.notify());
                draw_window_frame(window, cx)?;
            }
            let (children, bottom_bounds) = market.read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (probe.root_children.clone(), probe.bottom_panel_bounds)
            });
            if children.is_empty() {
                return Err(format!(
                    "bottom tab {label} did not expose market panel children at 960x760"
                ));
            }
            for (index, bounds) in children.iter().copied().enumerate() {
                require_bounds_inside_window(
                    bounds,
                    960.0,
                    760.0,
                    &format!("bottom tab {label} market child {index}"),
                )?;
            }
            let bottom_bounds = bottom_bounds
                .ok_or_else(|| format!("bottom tab {label} did not paint bottom panel"))?;
            require_bounds_inside_window(
                bottom_bounds,
                960.0,
                760.0,
                &format!("bottom tab {label} bottom panel"),
            )?;
        }

        // 已就绪列表重复点击当前/其他标签不得重新发出全量请求。
        let position_requests = Arc::new(AtomicUsize::new(0));
        let order_requests = Arc::new(AtomicUsize::new(0));
        let listing_gateway: Arc<CountingListingGateway> = Arc::new(CountingListingGateway {
            position_requests: position_requests.clone(),
            order_requests: order_requests.clone(),
        });
        app.update(cx, |app, cx| {
            app.market.update(cx, |panel, cx| {
                panel.position_gateway = Some(listing_gateway.clone());
                panel.order_gateway = Some(listing_gateway);
                panel.positions = sample_positions();
                panel.positions_status = PanelStatus::Ready;
                panel.orders = sample_orders();
                panel.orders_status = PanelStatus::Ready;
                panel.bottom_tab = BottomTab::Positions;
                panel.select_bottom_tab(BottomTab::Positions, cx);
                panel.select_bottom_tab(BottomTab::Positions, cx);
                panel.select_bottom_tab(BottomTab::Orders, cx);
                panel.select_bottom_tab(BottomTab::Orders, cx);
                panel.select_bottom_tab(BottomTab::Positions, cx);
            });
            cx.notify();
        });
        let position_request_count = position_requests.load(Ordering::SeqCst);
        let order_request_count = order_requests.load(Ordering::SeqCst);
        if position_request_count != 0 || order_request_count != 0 {
            return Err(format!(
                "selecting ready bottom tabs triggered duplicate loads: positions={position_request_count} orders={order_request_count}"
            ));
        }
        if !matches!(
            market.read_with(cx, |panel, _| panel.positions_status.clone()),
            PanelStatus::Ready
        ) {
            return Err("selecting a ready bottom tab changed positions status".to_owned());
        }

        window
            .update(cx, |_, window, _| window.remove_window())
            .map_err(|error| error.to_string())?;

        // 多行数据下底部列表可滚动，末行在默认与最小窗口下均可访问。
        for (width, height) in [(1_180.0_f32, 900.0_f32), (960.0_f32, 760.0_f32)] {
            let (scroll_window, scroll_app) = open_trade_app_window(cx, width, height).await?;
            configure_ready_trade_app(&scroll_app, cx);
            scroll_app.update(cx, |app, cx| {
                app.market.update(cx, |panel, cx| {
                    panel.positions = many_positions(30);
                    panel.positions_status = PanelStatus::Ready;
                    panel.orders = many_orders(30);
                    panel.orders_status = PanelStatus::Ready;
                    panel.bottom_tab = BottomTab::Positions;
                    cx.notify();
                });
                cx.notify();
            });
            for (label, tab) in [
                ("positions", BottomTab::Positions),
                ("orders", BottomTab::Orders),
            ] {
                scroll_app.update(cx, |app, cx| {
                    app.market.update(cx, |panel, cx| {
                        panel.bottom_tab = tab;
                        cx.notify();
                    });
                    cx.notify();
                });
                for _ in 0..2 {
                    scroll_app.update(cx, |_, cx| cx.notify());
                    draw_window_frame(scroll_window, cx)?;
                }
                let scroll_market = scroll_app.read_with(cx, |app, _| app.market.clone());
                verify_bottom_list_scrolls_to_last(
                    scroll_window,
                    &scroll_market,
                    width,
                    height,
                    &format!("{label} at {width:.0}x{height:.0}"),
                    cx,
                )
                .await?;
            }
            scroll_window
                .update(cx, |_, window, _| window.remove_window())
                .map_err(|error| error.to_string())?;
        }

        // 边界宽度：交易面板已移至图表下方，1099/1100/1180 宽度下均保持可见，
        // 横向紧凑条与工具栏均不得溢出。
        for width in [1_099.0_f32, 1_100.0_f32, 1_180.0_f32] {
            let (width_window, width_app) = open_trade_app_window(cx, width, 900.0).await?;
            configure_ready_trade_app(&width_app, cx);
            for _ in 0..3 {
                width_app.update(cx, |_, cx| cx.notify());
                draw_window_frame(width_window, cx)?;
            }
            let width_market = width_app.read_with(cx, |app, _| app.market.clone());
            let (
                trade_bounds,
                workspace_bounds,
                header_bounds,
                symbol_tabs,
                period_tabs,
                indicator_bounds,
                children,
            ) = width_market.read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (
                    probe.trade_panel_bounds,
                    probe.workspace_bounds,
                    probe.header_bounds,
                    probe.symbol_tabs.clone(),
                    probe.period_tabs.clone(),
                    probe.indicator_button_bounds,
                    probe.root_children.clone(),
                )
            });
            let trade_bounds = trade_bounds
                .ok_or_else(|| format!("trade panel should stay visible at {width:.0}px"))?;
            require_bounds_inside_window(
                trade_bounds,
                width,
                900.0,
                &format!("{width:.0}px trade panel"),
            )?;
            require_trade_panel_controls(
                &width_market,
                cx,
                trade_bounds,
                &format!("{width:.0}px trade panel"),
            )?;
            let workspace_bounds = workspace_bounds
                .ok_or_else(|| format!("trade app did not expose workspace at {width:.0}px"))?;
            let expected_workspace = market_chart_height(900.0);
            if (workspace_bounds.size.height.as_f32() - expected_workspace).abs() > 0.5 {
                return Err(format!(
                    "workspace height {:.1}px at {width:.0}px did not match expected {expected_workspace:.1}px",
                    workspace_bounds.size.height.as_f32()
                ));
            }
            let header_bounds = header_bounds
                .ok_or_else(|| format!("trade app did not expose chart header at {width:.0}px"))?;
            if header_bounds.size.width.as_f32() <= 0.0 {
                return Err(format!(
                    "chart header at {width:.0}px had non-positive width"
                ));
            }
            require_bounds_inside_window(
                header_bounds,
                width,
                900.0,
                &format!("{width:.0}px chart header"),
            )?;
            require_chart_toolbar(
                header_bounds,
                &symbol_tabs,
                2,
                &period_tabs,
                indicator_bounds,
                &format!("{width:.0}px chart header"),
            )?;
            require_order_book_rows_fit(
                &width_market,
                cx,
                expected_workspace,
                &format!("{width:.0}x900 order book"),
            )?;
            if width == 1_180.0 {
                let indicator_bounds = indicator_bounds.ok_or_else(|| {
                    format!("{width:.0}px chart header did not expose indicator button")
                })?;
                let indicator_center = point(
                    px(indicator_bounds.origin.x.as_f32()
                        + indicator_bounds.size.width.as_f32() / 2.0),
                    px(indicator_bounds.origin.y.as_f32()
                        + indicator_bounds.size.height.as_f32() / 2.0),
                );
                width_market.update(cx, |panel, _| {
                    panel.chart_plot.set(Default::default());
                });
                click_at(width_window, indicator_center, cx)?;
                draw_frame(width_window, &width_market, cx)?;
                let (show_indicators, body, plot_rendered, workspace_after) = width_market
                    .read_with(cx, |panel, _| {
                        let probe = panel.chart_layout_probe.borrow();
                        (
                            panel.show_indicators,
                            panel.chart_body_height.get(),
                            !panel.chart_plot.get().is_unset(),
                            probe
                                .workspace_bounds
                                .map(|bounds| bounds.size.height.as_f32()),
                        )
                    });
                if !show_indicators {
                    return Err(
                        "clicking indicator button at 1180x900 did not enable MACD/RSI".to_owned(),
                    );
                }
                let body = require_chart_body(body, "1180x900 indicators enabled")?;
                let expected_body = expected_body_for_viewport(900.0);
                if (body - expected_body).abs() > 0.5 {
                    return Err(format!(
                        "1180x900 indicators-on chart body {body:.1}px did not match expected {expected_body:.1}px"
                    ));
                }
                if chart_layout_with_indicators(body, true).is_none() {
                    return Err(format!(
                        "1180x900 indicators-on chart body {body:.1}px triggered insufficient-height placeholder"
                    ));
                }
                if !plot_rendered {
                    return Err(
                        "1180x900 indicators-on chart rendered the insufficient-height placeholder instead of a chart canvas"
                            .to_owned(),
                    );
                }
                if workspace_after.is_none_or(|height| (height - expected_workspace).abs() > 0.5) {
                    return Err(format!(
                        "1180x900 indicators toggle changed workspace height to {workspace_after:?} instead of {expected_workspace:.1}px"
                    ));
                }
            }
            if children.is_empty() {
                return Err(format!(
                    "trade app did not expose market panel children at {width:.0}px"
                ));
            }
            for (index, bounds) in children.iter().copied().enumerate() {
                require_bounds_inside_window(
                    bounds,
                    width,
                    900.0,
                    &format!("{width:.0}px market child {index}"),
                )?;
            }
            width_window
                .update(cx, |_, window, _| window.remove_window())
                .map_err(|error| error.to_string())?;
        }

        // 宽屏 1400×900：图表工作区、图表下方交易面板、订单簿与底部面板均可见且不溢出。
        let (wide_window, wide_app) = open_trade_app_window(cx, 1_400.0, 900.0).await?;
        configure_ready_trade_app(&wide_app, cx);
        for _ in 0..3 {
            wide_app.update(cx, |_, cx| cx.notify());
            draw_window_frame(wide_window, cx)?;
        }
        let wide_market = wide_app.read_with(cx, |app, _| app.market.clone());
        require_ticker_bar_layout(&wide_market, cx, "wide ready", 6, true, 1400.0, 900.0)?;
        let (trade_bounds, workspace_bounds, order_book_bounds, bottom_bounds, children) =
            wide_market.read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (
                    probe.trade_panel_bounds,
                    probe.workspace_bounds,
                    probe.order_book_bounds,
                    probe.bottom_panel_bounds,
                    probe.root_children.clone(),
                )
            });
        let trade_bounds =
            trade_bounds.ok_or("wide layout did not render trade panel at 1400px")?;
        require_bounds_inside_window(trade_bounds, 1400.0, 900.0, "wide trade panel")?;
        require_trade_panel_controls(&wide_market, cx, trade_bounds, "wide trade panel")?;
        let workspace_bounds =
            workspace_bounds.ok_or("wide layout did not render chart workspace at 1400px")?;
        require_bounds_inside_window(workspace_bounds, 1400.0, 900.0, "wide chart workspace")?;
        let expected_wide_workspace = market_chart_height(900.0);
        if (workspace_bounds.size.height.as_f32() - expected_wide_workspace).abs() > 0.5 {
            return Err(format!(
                "wide workspace height {:.1}px did not match expected {expected_wide_workspace:.1}px",
                workspace_bounds.size.height.as_f32()
            ));
        }
        let order_book_bounds =
            order_book_bounds.ok_or("wide layout did not render order book at 1400px")?;
        require_bounds_inside_window(order_book_bounds, 1400.0, 900.0, "wide order book")?;
        if (order_book_bounds.size.height.as_f32() - workspace_bounds.size.height.as_f32()).abs()
            > 2.5
        {
            return Err(format!(
                "wide order book height {:.1}px did not match workspace height {:.1}px",
                order_book_bounds.size.height.as_f32(),
                workspace_bounds.size.height.as_f32()
            ));
        }
        let bottom_bounds =
            bottom_bounds.ok_or("wide layout did not render bottom panel at 1400px")?;
        require_bounds_inside_window(bottom_bounds, 1400.0, 900.0, "wide bottom panel")?;
        require_stacked_order(
            workspace_bounds,
            trade_bounds,
            bottom_bounds,
            "wide 1400x900 layout",
        )?;
        require_order_book_rows_fit(
            &wide_market,
            cx,
            expected_wide_workspace,
            "wide 1400x900 layout",
        )?;
        if children.is_empty() {
            return Err("wide layout did not expose market panel children".to_owned());
        }
        for (index, bounds) in children.iter().copied().enumerate() {
            require_bounds_inside_window(
                bounds,
                1400.0,
                900.0,
                &format!("wide market child {index}"),
            )?;
        }

        // 交易面板仅切换本地界面状态，不触发任何网络/下单调用。
        let center_of = |bounds: Bounds<gpui_kit::Pixels>| {
            point(
                px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0),
                px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0),
            )
        };
        let read_price = |market: &Entity<MarketPanel>, cx: &AsyncApp| -> (String, bool) {
            market.read_with(cx, |panel, cx| {
                (
                    panel.trade_price.read(cx).value().to_string(),
                    panel.trade_price_manual,
                )
            })
        };
        let (initial_side, initial_type, initial_price, initial_manual) =
            wide_market.read_with(cx, |panel, cx| {
                (
                    panel.trade_side,
                    panel.trade_order_type,
                    panel.trade_price.read(cx).value().to_string(),
                    panel.trade_price_manual,
                )
            });
        if initial_side != TradeSide::Buy
            || initial_type != TradeOrderType::Limit
            || initial_price != "44300.00"
            || initial_manual
        {
            return Err(format!(
                "wide trade panel did not default to buy/limit/bid price: side={initial_side:?} type={initial_type:?} price={initial_price:?} manual={initial_manual}"
            ));
        }
        let (side_buttons, order_type_trigger, price_bounds) =
            wide_market.read_with(cx, |panel, _| {
                let probe = panel.chart_layout_probe.borrow();
                (
                    probe.trade_side_buttons,
                    probe.trade_order_type_trigger,
                    probe.trade_price_bounds,
                )
            });
        let buy_bounds = side_buttons[0].ok_or("trade buy button did not paint at 1400px")?;
        let sell_bounds = side_buttons[1].ok_or("trade sell button did not paint at 1400px")?;
        let order_type_trigger =
            order_type_trigger.ok_or("trade panel did not expose order type dropdown trigger")?;

        click_at(wide_window, center_of(sell_bounds), cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        if wide_market.read_with(cx, |panel, _| panel.trade_side) != TradeSide::Sell {
            return Err("clicking sell button did not select sell side".to_owned());
        }
        if read_price(&wide_market, cx).0 != "44310.00" {
            return Err(format!(
                "selecting sell side did not reset price to ask: {:?}",
                read_price(&wide_market, cx)
            ));
        }
        click_at(wide_window, center_of(buy_bounds), cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        if wide_market.read_with(cx, |panel, _| panel.trade_side) != TradeSide::Buy {
            return Err("clicking buy button did not select buy side".to_owned());
        }
        if read_price(&wide_market, cx).0 != "44300.00" {
            return Err(format!(
                "selecting buy side did not reset price to bid: {:?}",
                read_price(&wide_market, cx)
            ));
        }

        // 手动编辑后模拟行情/订单簿刷新，输入值不得被默认价覆盖。
        replace_trade_price_text(wide_window, &wide_market, "12345.00", cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        let (manual_price, manual_flag) = read_price(&wide_market, cx);
        if manual_price != "12345.00" || !manual_flag {
            return Err(format!(
                "manual price edit was not recorded: price={manual_price:?} manual={manual_flag}"
            ));
        }
        wide_market.update(cx, |panel, cx| {
            let mut book = sample_order_book();
            book.bids[0].price = "44400.00".parse().expect("valid bid");
            book.asks[0].price = "44410.00".parse().expect("valid ask");
            panel.order_book = Some(book);
            let mut ticker = sample_ticker();
            ticker.price = "44405.00".parse().expect("valid ticker");
            panel.ticker = Some(ticker);
            panel.sync_trade_price_from_market(cx);
            cx.notify();
        });
        draw_frame(wide_window, &wide_market, cx)?;
        let (refreshed_price, refreshed_manual) = read_price(&wide_market, cx);
        if refreshed_price != "12345.00" || !refreshed_manual {
            return Err(format!(
                "market refresh overwrote manual price: price={refreshed_price:?} manual={refreshed_manual}"
            ));
        }

        // 清空价格输入视为手动编辑：默认价不变或变化时刷新都不得回填覆盖用户输入。
        replace_trade_price_text(wide_window, &wide_market, "", cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        let (cleared_price, cleared_manual) = read_price(&wide_market, cx);
        if !cleared_price.is_empty() || !cleared_manual {
            return Err(format!(
                "clearing price did not remain a manual edit: price={cleared_price:?} manual={cleared_manual}"
            ));
        }
        wide_market.update(cx, |panel, cx| {
            panel.sync_trade_price_from_market(cx);
            cx.notify();
        });
        draw_frame(wide_window, &wide_market, cx)?;
        let (same_default_price, same_default_manual) = read_price(&wide_market, cx);
        if !same_default_price.is_empty() || !same_default_manual {
            return Err(format!(
                "market refresh with unchanged default refilled cleared price: price={same_default_price:?} manual={same_default_manual}"
            ));
        }
        wide_market.update(cx, |panel, cx| {
            let mut book = sample_order_book();
            book.bids[0].price = "44450.00".parse().expect("valid bid");
            book.asks[0].price = "44410.00".parse().expect("valid ask");
            panel.order_book = Some(book);
            panel.sync_trade_price_from_market(cx);
            cx.notify();
        });
        draw_frame(wide_window, &wide_market, cx)?;
        let (changed_default_price, changed_default_manual) = read_price(&wide_market, cx);
        if !changed_default_price.is_empty() || !changed_default_manual {
            return Err(format!(
                "market refresh with changed default refilled cleared price: price={changed_default_price:?} manual={changed_default_manual}"
            ));
        }

        // 再次点击当前方向按钮会同步回最新默认买一价并清除手动标记。
        click_at(wide_window, center_of(buy_bounds), cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        let (synced_price, synced_manual) = read_price(&wide_market, cx);
        if synced_price != "44450.00" || synced_manual {
            return Err(format!(
                "clicking buy button did not restore default bid: price={synced_price:?} manual={synced_manual}"
            ));
        }

        // 展开订单类型下拉并选择市价单：价格显示“市价”且不可编辑；切换方向仍保持市价单占位。
        let select_order_type = |key: &'static str, cx: &mut AsyncApp| -> Result<(), String> {
            click_at(wide_window, center_of(order_type_trigger), cx)?;
            draw_frame(wide_window, &wide_market, cx)?;
            press_key_at(wide_window, key, cx)?;
            draw_frame(wide_window, &wide_market, cx)?;
            press_key_at(wide_window, "enter", cx)?;
            draw_frame(wide_window, &wide_market, cx)?;
            draw_frame(wide_window, &wide_market, cx)?;
            Ok(())
        };
        select_order_type("down", cx)?;
        if wide_market.read_with(cx, |panel, _| panel.trade_order_type) != TradeOrderType::Market {
            return Err(
                "selecting market from order type dropdown did not select Market".to_owned(),
            );
        }
        let (market_price, _) = read_price(&wide_market, cx);
        if market_price != "市价" {
            return Err(format!(
                "market order type displayed {market_price:?} instead of 市价"
            ));
        }
        let price_bounds =
            price_bounds.ok_or("trade panel did not expose price input bounds at 1400px")?;
        type_text_at(wide_window, center_of(price_bounds), "999", cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        let (disabled_price, _) = read_price(&wide_market, cx);
        if disabled_price != "市价" {
            return Err(format!(
                "market order type price input accepted edits: {disabled_price:?}"
            ));
        }
        click_at(wide_window, center_of(sell_bounds), cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        if wide_market.read_with(cx, |panel, _| panel.trade_side) != TradeSide::Sell {
            return Err("clicking sell button in market mode did not select sell side".to_owned());
        }
        if read_price(&wide_market, cx).0 != "市价" {
            return Err("market mode price placeholder changed after side switch".to_owned());
        }

        // 切回限价单：恢复当前方向（卖出）默认卖一价。
        select_order_type("up", cx)?;
        if wide_market.read_with(cx, |panel, _| panel.trade_order_type) != TradeOrderType::Limit {
            return Err("selecting limit from order type dropdown did not select Limit".to_owned());
        }
        let (limit_price, limit_manual) = read_price(&wide_market, cx);
        if limit_price != "44410.00" || limit_manual {
            return Err(format!(
                "switching back to limit did not restore current side default ask: price={limit_price:?} manual={limit_manual}"
            ));
        }

        let percent_buttons = wide_market.read_with(cx, |panel, _| {
            panel
                .chart_layout_probe
                .borrow()
                .trade_percent_buttons
                .clone()
        });
        let hundred_percent = percent_buttons
            .get(4)
            .copied()
            .ok_or("trade panel did not render 100% shortcut at 1400px")?;
        click_at(wide_window, center_of(hundred_percent), cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        if wide_market.read_with(cx, |panel, _| panel.trade_percent) != 100 {
            return Err("clicking 100% shortcut did not update local trade percent".to_owned());
        }

        // 手动编辑价格后切换交易对：清除手动状态并重置为新交易对默认价/空值。
        replace_trade_price_text(wide_window, &wide_market, "12345.00", cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        let (edited_symbol_price, edited_symbol_manual) = read_price(&wide_market, cx);
        if edited_symbol_price != "12345.00" || !edited_symbol_manual {
            return Err(format!(
                "manual price before symbol switch was not recorded: price={edited_symbol_price:?} manual={edited_symbol_manual}"
            ));
        }
        let symbol_tabs = wide_market.read_with(cx, |panel, _| {
            panel.chart_layout_probe.borrow().symbol_tabs.clone()
        });
        let next_symbol = symbol_tabs
            .get(1)
            .copied()
            .ok_or("wide trade panel did not expose second symbol tab")?;
        click_at(wide_window, center_of(next_symbol), cx)?;
        draw_frame(wide_window, &wide_market, cx)?;
        let (switched_symbol, switched_display, switched_price, switched_manual) = wide_market
            .read_with(cx, |panel, cx| {
                (
                    panel.market_symbol,
                    panel.display_symbol,
                    panel.trade_price.read(cx).value().to_string(),
                    panel.trade_price_manual,
                )
            });
        if switched_symbol != "BNB-USDT"
            || switched_display != "BNB/USDT"
            || !switched_price.is_empty()
            || switched_manual
        {
            return Err(format!(
                "switching market after manual edit did not reset price: symbol={switched_symbol} display={switched_display} price={switched_price:?} manual={switched_manual}"
            ));
        }
        wide_market.update(cx, |panel, cx| {
            let mut book = sample_order_book();
            book.bids[0].price = "310.50".parse().expect("valid bid");
            book.asks[0].price = "310.60".parse().expect("valid ask");
            panel.order_book = Some(book);
            panel.sync_trade_price_from_market(cx);
            cx.notify();
        });
        draw_frame(wide_window, &wide_market, cx)?;
        let (switched_market_price, switched_market_manual) = read_price(&wide_market, cx);
        if switched_market_price != "310.60" || switched_market_manual {
            return Err(format!(
                "new market default did not apply after symbol switch: price={switched_market_price:?} manual={switched_market_manual}"
            ));
        }
        let switched_trade_bounds = wide_market.read_with(cx, |panel, _| {
            panel.chart_layout_probe.borrow().trade_panel_bounds
        });
        let switched_trade_bounds = switched_trade_bounds
            .ok_or("wide BNB trade panel did not expose bounds after symbol switch")?;
        require_trade_panel_controls(
            &wide_market,
            cx,
            switched_trade_bounds,
            "wide BNB/USDT trade panel",
        )?;

        wide_window
            .update(cx, |_, window, _| window.remove_window())
            .map_err(|error| error.to_string())?;

        // 无交易所网关时仅显示行情报价管理，不渲染行情条/工作区/交易面板。
        let (no_exchange_window, no_exchange_panel) =
            open_panel_window(cx, PanelKind::Spot, 1_180.0, 900.0).await?;
        no_exchange_panel.update(cx, |panel, cx| {
            panel.exchange_gateway = None;
            panel.show_quote_management = true;
            panel.gateway = None;
            let mut probe = panel.chart_layout_probe.borrow_mut();
            probe.ticker_bar_bounds = None;
            probe.workspace_bounds = None;
            probe.order_book_bounds = None;
            probe.trade_panel_bounds = None;
            probe.root_children.clear();
            drop(probe);
            cx.notify();
        });
        draw_frames(no_exchange_window, &no_exchange_panel, cx).await?;
        let (
            ticker_bar,
            workspace,
            trade_panel,
            order_book,
            no_exchange_root_children,
            bottom_panel,
        ) = no_exchange_panel.read_with(cx, |panel, _| {
            let probe = panel.chart_layout_probe.borrow();
            (
                probe.ticker_bar_bounds,
                probe.workspace_bounds,
                probe.trade_panel_bounds,
                probe.order_book_bounds,
                probe.root_children.len(),
                probe.bottom_panel_bounds,
            )
        });
        if ticker_bar.is_some()
            || workspace.is_some()
            || trade_panel.is_some()
            || order_book.is_some()
            || no_exchange_root_children != 1
        {
            return Err(format!(
                "no-exchange view leaked exchange layout: ticker={ticker_bar:?} workspace={workspace:?} trade={trade_panel:?} order_book={order_book:?} root_children={no_exchange_root_children}"
            ));
        }
        let bottom_panel =
            bottom_panel.ok_or("no-exchange view did not render quote management panel")?;
        require_bounds_inside_window(bottom_panel, 1_180.0, 900.0, "no-exchange bottom panel")?;
        no_exchange_window
            .update(cx, |_, window, _| window.remove_window())
            .map_err(|error| error.to_string())?;

        eprintln!(
            "headless 960px TradeApp check: chart_header_width={:.1}px period_buttons={} hourly_rows=4+2 alert_body={:.1}px panel_children={}",
            header.size.width.as_f32(),
            period_tabs.len(),
            app_body_height,
            root_children.len()
        );
        Ok(())
    }

    async fn run_headless_chart_matrix(cx: &mut AsyncApp) -> Result<(), String> {
        let standard_body = expected_standard_body();
        let theme_ok = cx.update(|cx| {
            let theme = gpui_kit::component::Theme::global(cx);
            let background: gpui_kit::Hsla = gpui_kit::rgb(crate::ui::theme::HYPERLIQUID_BG).into();
            let primary: gpui_kit::Hsla =
                gpui_kit::rgb(crate::ui::theme::HYPERLIQUID_PRIMARY).into();
            let bullish: gpui_kit::Hsla =
                gpui_kit::rgb(crate::ui::theme::HYPERLIQUID_BULLISH).into();
            let bearish: gpui_kit::Hsla =
                gpui_kit::rgb(crate::ui::theme::HYPERLIQUID_BEARISH).into();
            theme.is_dark()
                && theme.colors.background == background
                && theme.colors.primary == primary
                && theme.colors.chart_bullish == bullish
                && theme.colors.chart_bearish == bearish
        });
        if !theme_ok {
            return Err(
                "Hyperliquid dark theme tokens were not applied in headless runtime".to_owned(),
            );
        }

        let (window, panel) = open_panel_window(cx, PanelKind::Futures, 1_600.0, 1_000.0).await?;
        panel.update(cx, |panel, cx| {
            panel.order_book = Some(sample_order_book());
            panel.order_book_error = None;
            cx.notify();
        });
        draw_frames(window, &panel, cx).await?;
        let normal_body = require_chart_body(chart_body(&panel, cx), "standard panel")?;
        require_order_book_rows_fit(
            &panel,
            cx,
            market_chart_height(1000.0),
            "1600x1000 standard panel",
        )?;
        if (normal_body - standard_body).abs() > 0.5 {
            return Err(format!(
                "standard chart body {normal_body:.1}px did not match expected {standard_body:.1}px"
            ));
        }
        if !panel_has_chart_layout(&panel, cx, normal_body) {
            return Err(format!(
                "standard chart body {normal_body:.1}px did not produce a valid layout"
            ));
        }

        panel.update(cx, |panel, cx| {
            panel.chart_tab = super::ChartTab::Intraday;
            panel.hovered_kline = None;
            cx.notify();
        });
        verify_horizontal_paint_widths(window, &panel, cx, "intraday", false).await?;
        panel.update(cx, |panel, cx| {
            panel.chart_tab = super::ChartTab::Kline(KlineInterval::OneMinute);
            panel.hovered_kline = None;
            cx.notify();
        });
        verify_horizontal_paint_widths(window, &panel, cx, "candlestick", false).await?;

        // 点击“指标”按钮：副图出现、主图高度变化，但主体测量高度保持不变。
        let indicator_bounds = panel.read_with(cx, |panel, _| {
            panel.chart_layout_probe.borrow().indicator_button_bounds
        });
        let indicator_bounds =
            indicator_bounds.ok_or("indicator button did not expose bounds at 1600px")?;
        let indicator_center = point(
            px(indicator_bounds.origin.x.as_f32() + indicator_bounds.size.width.as_f32() / 2.0),
            px(indicator_bounds.origin.y.as_f32() + indicator_bounds.size.height.as_f32() / 2.0),
        );
        let layout_off = chart_layout_with_indicators(normal_body, false)
            .ok_or("hidden-indicator layout should be valid")?;
        let layout_on = chart_layout_with_indicators(normal_body, true)
            .ok_or("shown-indicator layout should be valid")?;
        let expected_main_delta = MACD_SECTION_HEIGHT + RSI_SECTION_HEIGHT;
        if (layout_off.main_height - layout_on.main_height - expected_main_delta).abs() > 1e-3 {
            return Err(format!(
                "indicator toggle did not change main height by {expected_main_delta:.1}px"
            ));
        }
        click_at(window, indicator_center, cx)?;
        draw_frame(window, &panel, cx)?;
        if !panel.read_with(cx, |panel, _| panel.show_indicators) {
            return Err("clicking indicator button did not enable MACD/RSI sections".to_owned());
        }
        let toggled_on_body =
            require_chart_body(chart_body(&panel, cx), "indicators enabled panel")?;
        if (toggled_on_body - normal_body).abs() > 0.5 {
            return Err(format!(
                "enabling indicators changed chart body height from {normal_body:.1}px to {toggled_on_body:.1}px"
            ));
        }
        verify_horizontal_paint_widths(window, &panel, cx, "indicators-on", true).await?;

        let indicator_bounds = panel.read_with(cx, |panel, _| {
            panel.chart_layout_probe.borrow().indicator_button_bounds
        });
        let indicator_bounds =
            indicator_bounds.ok_or("indicator button did not expose bounds after redraw")?;
        let indicator_center = point(
            px(indicator_bounds.origin.x.as_f32() + indicator_bounds.size.width.as_f32() / 2.0),
            px(indicator_bounds.origin.y.as_f32() + indicator_bounds.size.height.as_f32() / 2.0),
        );
        click_at(window, indicator_center, cx)?;
        draw_frame(window, &panel, cx)?;
        if panel.read_with(cx, |panel, _| panel.show_indicators) {
            return Err(
                "clicking indicator button again did not hide MACD/RSI sections".to_owned(),
            );
        }
        verify_horizontal_paint_widths(window, &panel, cx, "indicators-off", false).await?;

        resize_and_draw(window, &panel, 1_200.0, 300.0, cx).await?;
        let compressed_body = require_chart_body(chart_body(&panel, cx), "compressed panel")?;
        if compressed_body >= normal_body {
            return Err(format!(
                "compressed chart body {compressed_body:.1}px did not shrink below {normal_body:.1}px"
            ));
        }
        if panel_has_chart_layout(&panel, cx, compressed_body) {
            return Err(format!(
                "compressed chart body {compressed_body:.1}px unexpectedly produced a full layout"
            ));
        }

        resize_and_draw(window, &panel, 1_600.0, 1_000.0, cx).await?;
        let restored_body = require_chart_body(chart_body(&panel, cx), "restored panel")?;
        if (restored_body - normal_body).abs() > 0.5 {
            return Err(format!(
                "restored chart body {restored_body:.1}px did not recover to {normal_body:.1}px"
            ));
        }
        if !panel_has_chart_layout(&panel, cx, restored_body) {
            return Err(format!(
                "restored chart body {restored_body:.1}px did not recover a valid layout"
            ));
        }

        // 窗口高度变化时图表工作区维持视口约一半，主体高度随之更新。
        resize_and_draw(window, &panel, 1_600.0, 1_200.0, cx).await?;
        let tall_body = require_chart_body(chart_body(&panel, cx), "tall panel")?;
        let expected_tall_body = expected_body_for_viewport(1200.0);
        if (tall_body - expected_tall_body).abs() > 0.5 {
            return Err(format!(
                "tall viewport measured chart body {tall_body:.1}px instead of {expected_tall_body:.1}px"
            ));
        }
        let tall_workspace_height = panel.read_with(cx, |panel, _| {
            panel
                .chart_layout_probe
                .borrow()
                .workspace_bounds
                .map(|bounds| bounds.size.height.as_f32())
        });
        let tall_workspace_height =
            tall_workspace_height.ok_or("tall viewport did not expose chart workspace bounds")?;
        let expected_tall_workspace = market_chart_height(1200.0);
        if (tall_workspace_height - expected_tall_workspace).abs() > 0.5 {
            return Err(format!(
                "tall viewport workspace height {tall_workspace_height:.1}px did not match expected {expected_tall_workspace:.1}px"
            ));
        }
        resize_and_draw(window, &panel, 1_600.0, 1_000.0, cx).await?;
        let resized_back_body = require_chart_body(chart_body(&panel, cx), "resized back panel")?;
        if (resized_back_body - normal_body).abs() > 0.5 {
            return Err(format!(
                "resizing back to 1600x1000 measured chart body {resized_back_body:.1}px instead of {normal_body:.1}px"
            ));
        }

        // 单帧收紧到零主体高度时也必须立即回写测量值，不能永久保留旧布局。
        window
            .update(cx, |_, window, app| {
                window.resize(size(px(1_200.0), px(100.0)));
                window.bounds_changed(app);
            })
            .map_err(|error| error.to_string())?;
        draw_frame(window, &panel, cx)?;
        let zero_body =
            require_chart_body(chart_body(&panel, cx), "single-frame zero-height panel")?;
        if zero_body > 0.5 || panel_has_chart_layout(&panel, cx, zero_body) {
            return Err(format!(
                "single-frame zero-height panel kept stale body height {zero_body:.1}px"
            ));
        }
        resize_and_draw(window, &panel, 1_600.0, 1_000.0, cx).await?;
        let zero_restored =
            require_chart_body(chart_body(&panel, cx), "restored from zero height")?;
        if (zero_restored - normal_body).abs() > 0.5 {
            return Err(format!(
                "zero-height panel did not recover to {normal_body:.1}px (got {zero_restored:.1}px)"
            ));
        }

        // 未测量状态首帧先渲染占位，不按标称高度绘制旧图表。
        let (small_window, small_panel) =
            open_panel_window(cx, PanelKind::Futures, 1_200.0, 300.0).await?;
        small_panel.update(cx, |panel, _| {
            panel.chart_body_height.set(None);
            panel.chart_plot.set(Default::default());
        });
        if chart_body(&small_panel, cx).is_some() {
            return Err("new panel unexpectedly started with a measured chart body".to_owned());
        }
        draw_frame(small_window, &small_panel, cx)?;
        if !small_panel.read_with(cx, |panel, _| panel.chart_plot.get().is_unset()) {
            return Err(
                "unmeasured first frame rendered a chart canvas before measuring".to_owned(),
            );
        }
        let initial_compressed_body =
            require_chart_body(chart_body(&small_panel, cx), "short first frame")?;
        if initial_compressed_body >= normal_body
            || panel_has_chart_layout(&small_panel, cx, initial_compressed_body)
        {
            return Err(format!(
                "first frame in a short window measured {initial_compressed_body:.1}px instead of degrading"
            ));
        }
        resize_and_draw(small_window, &small_panel, 1_600.0, 1_000.0, cx).await?;
        let initial_restored_body =
            require_chart_body(chart_body(&small_panel, cx), "short window restore")?;
        if (initial_restored_body - normal_body).abs() > 0.5 {
            return Err(format!(
                "short window did not recover from {initial_compressed_body:.1}px to {normal_body:.1}px (got {initial_restored_body:.1}px)"
            ));
        }
        small_window
            .update(cx, |_, window, _| window.remove_window())
            .map_err(|error| error.to_string())?;

        resize_and_draw(window, &panel, 1_000.0, 1_000.0, cx).await?;
        let narrow_right = canvas_right_edge(&panel, cx, 40);
        resize_and_draw(window, &panel, 2_400.0, 1_000.0, cx).await?;
        let wide_right = canvas_right_edge(&panel, cx, 40);
        let wide_body = require_chart_body(chart_body(&panel, cx), "wide panel")?;
        if wide_right <= narrow_right || (wide_body - normal_body).abs() > 0.5 {
            return Err(format!(
                "width resize did not grow canvas width while keeping body stable: narrow={narrow_right:.1}px wide={wide_right:.1}px body={:.1}px",
                wide_body
            ));
        }

        let states = [
            ("loading", None, None, 0_usize),
            (
                "failed",
                None,
                Some("网络错误：mock provider unavailable".to_owned()),
                0,
            ),
            (
                "empty",
                Some(sample_series(KlineInterval::OneMinute, 0, false)),
                None,
                0,
            ),
            (
                "stale-ready",
                Some(sample_series(KlineInterval::OneMinute, 40, false)),
                Some("网络错误：refresh failed".to_owned()),
                40,
            ),
            (
                "single",
                Some(sample_series(KlineInterval::OneMinute, 1, false)),
                None,
                1,
            ),
            (
                "two",
                Some(sample_series(KlineInterval::OneMinute, 2, false)),
                None,
                2,
            ),
            (
                "degenerate",
                Some(sample_series(KlineInterval::OneMinute, 2, true)),
                None,
                2,
            ),
        ];
        let state_count = states.len();

        for (label, series, error, expected_points) in states {
            panel.update(cx, |panel, cx| {
                let state = &mut panel.klines[0];
                state.series = series;
                state.error = error;
                panel.chart_tab = super::ChartTab::Intraday;
                panel.hovered_kline = None;
                cx.notify();
            });
            draw_frames(window, &panel, cx).await?;
            let body = require_chart_body(chart_body(&panel, cx), label)?;
            if (body - standard_body).abs() > 0.5 || !panel_has_chart_layout(&panel, cx, body) {
                return Err(format!("{label} state changed chart body to {body:.1}px"));
            }
            if expected_points > 0 {
                let hit = panel.read_with(cx, |panel, _| {
                    panel
                        .chart_plot
                        .get()
                        .hover_index_even(100.0, expected_points)
                });
                if hit.is_none() {
                    return Err(format!(
                        "{label} state did not render a canvas plot mapping"
                    ));
                }
            }
        }

        // 页眉错误通知：长文案在最小宽度下截断不溢出，关闭后隐藏且恢复后重置。
        resize_and_draw(window, &panel, 960.0, 760.0, cx).await?;
        let long_error =
            "行情源暂时不可用，请稍后重试（EXCHANGE_UNAVAILABLE）：这是一条用于验证截断的较长错误文案"
                .to_owned();
        panel.update(cx, |panel, cx| {
            panel.ticker = None;
            panel.ticker_error = Some(long_error.clone());
            panel.klines[0].series = None;
            panel.klines[0].error = Some(long_error.clone());
            panel.order_book = None;
            panel.order_book_error = Some(long_error.clone());
            panel.dismissed_alert = None;
            panel.chart_tab = super::ChartTab::Intraday;
            panel.hovered_kline = None;
            let mut probe = panel.chart_layout_probe.borrow_mut();
            probe.alert_bounds = None;
            probe.alert_close_bounds = None;
            drop(probe);
            cx.notify();
        });
        draw_frames(window, &panel, cx).await?;
        let alert_body = require_chart_body(chart_body(&panel, cx), "alert banner")?;
        let expected_alert_body = expected_body_for(760.0, true);
        if (alert_body - expected_alert_body).abs() > 0.5 {
            return Err(format!(
                "alert banner at 960x760 changed chart body to {alert_body:.1}px instead of {expected_alert_body:.1}px"
            ));
        }
        let (alert_bounds, close_bounds) = panel.read_with(cx, |panel, _| {
            let probe = panel.chart_layout_probe.borrow();
            (probe.alert_bounds, probe.alert_close_bounds)
        });
        let alert_bounds = alert_bounds.ok_or("exchange alert banner did not paint")?;
        let close_bounds = close_bounds.ok_or("exchange alert close button did not paint")?;
        let alert_left = alert_bounds.origin.x.as_f32();
        let alert_right = alert_left + alert_bounds.size.width.as_f32();
        if alert_bounds.size.width.as_f32() <= 0.0 || alert_left < 15.5 || alert_right > 944.5 {
            return Err(format!(
                "exchange alert banner bounds {alert_left:.1}..={alert_right:.1} escaped panel padding at 960px"
            ));
        }
        let close_left = close_bounds.origin.x.as_f32();
        let close_right = close_left + close_bounds.size.width.as_f32();
        if close_bounds.size.width.as_f32() <= 0.0
            || close_left < alert_left - 0.5
            || close_right > alert_right + 0.5
        {
            return Err(format!(
                "exchange alert close button bounds {close_left:.1}..={close_right:.1} escaped banner {alert_left:.1}..={alert_right:.1}"
            ));
        }
        let close_center = point(
            px(close_left + close_bounds.size.width.as_f32() / 2.0),
            px(close_bounds.origin.y.as_f32() + close_bounds.size.height.as_f32() / 2.0),
        );
        click_at(window, close_center, cx)?;
        let dismissed = panel.read_with(cx, |panel, _| panel.dismissed_alert.clone());
        if dismissed.as_deref() != Some(long_error.as_str()) {
            return Err(format!(
                "clicking alert close button recorded {dismissed:?} instead of the alert message"
            ));
        }
        panel.update(cx, |panel, cx| {
            let mut probe = panel.chart_layout_probe.borrow_mut();
            probe.alert_bounds = None;
            probe.alert_close_bounds = None;
            drop(probe);
            cx.notify();
        });
        draw_frame(window, &panel, cx)?;
        if panel.read_with(cx, |panel, _| {
            panel.chart_layout_probe.borrow().alert_bounds.is_some()
        }) {
            return Err("exchange alert banner remained visible after manual close".to_owned());
        }
        panel.update(cx, |panel, cx| {
            panel.ticker_error = None;
            panel.order_book_error = None;
            for state in &mut panel.klines {
                state.error = None;
            }
            panel.reset_dismissed_alert_if_recovered();
            cx.notify();
        });
        if panel.read_with(cx, |panel, _| panel.dismissed_alert.is_some()) {
            return Err("exchange alert dismissal was not reset after recovery".to_owned());
        }

        window
            .update(cx, |_, window, _| window.remove_window())
            .map_err(|error| error.to_string())?;

        for (kind, label, expected_symbol) in [
            (PanelKind::Spot, "BTC/USDT market panel", "BTC/USDT"),
            (
                PanelKind::UsStockToken,
                "SOXL/USDT market panel",
                "SOXL/USDT",
            ),
        ] {
            let (window, panel) = open_panel_window(cx, kind, 1_600.0, 1_100.0).await?;
            draw_frames(window, &panel, cx).await?;
            let display_symbol = panel.read_with(cx, |panel, _| panel.display_symbol);
            if display_symbol != expected_symbol {
                return Err(format!(
                    "{label} displayed {display_symbol:?} instead of {expected_symbol:?}"
                ));
            }
            let body = require_chart_body(chart_body(&panel, cx), label)?;
            let expected_market_body = expected_body_for_viewport(1100.0);
            if (body - expected_market_body).abs() > 0.5 {
                return Err(format!(
                    "{label} produced chart body {body:.1}px instead of {expected_market_body:.1}px"
                ));
            }
            let trade_panel_bounds = panel.read_with(cx, |panel, _| {
                panel.chart_layout_probe.borrow().trade_panel_bounds
            });
            let trade_panel_bounds = trade_panel_bounds
                .ok_or_else(|| format!("{label} did not expose trade panel bounds"))?;
            require_trade_panel_controls(&panel, cx, trade_panel_bounds, label)?;
            window
                .update(cx, |_, window, _| window.remove_window())
                .map_err(|error| error.to_string())?;
        }

        run_full_app_min_width_check(cx).await?;

        eprintln!(
            "headless runtime matrix: normal_body={normal_body:.1} compressed_body={compressed_body:.1} restored_body={restored_body:.1} zero_body={zero_body:.1} initial_compressed_body={initial_compressed_body:.1} initial_restored_body={initial_restored_body:.1} canvas_right_narrow={narrow_right:.1} canvas_right_wide={wide_right:.1} states={}",
            state_count
        );
        Ok(())
    }

    #[test]
    fn market_workspace_height_reserves_bottom_panel_and_alert_budget() {
        // 960×760：无告警时 760-353-84 = 323；告警时再让出 36px 横幅 → 287。
        assert_eq!(market_workspace_height(760.0, false), 323.0);
        assert_eq!(market_workspace_height(760.0, true), 287.0);
        // 960×760 两种状态下底部信息区都保留最小高度 92px。
        for alert in [false, true] {
            let workspace = market_workspace_height(760.0, alert);
            let reserve = if alert { 36.0 } else { 0.0 };
            let bottom = 760.0 - MARKET_FIXED_VERTICAL_CHROME - workspace - reserve + 0.0;
            assert!(
                (bottom - MARKET_BOTTOM_PANEL_MIN_HEIGHT).abs() < 0.5,
                "bottom panel should keep {MARKET_BOTTOM_PANEL_MIN_HEIGHT}px (alert={alert}, got {bottom})"
            );
        }
        // 图表主体在最小窗口两种状态下仍可绘制（含开启 MACD/RSI 副图的紧凑布局）。
        for alert in [false, true] {
            let body = expected_body_for(760.0, alert);
            for show_indicators in [false, true] {
                assert!(
                    chart_layout_with_indicators(body, show_indicators).is_some(),
                    "chart body {body} must stay drawable (alert={alert}, indicators={show_indicators})"
                );
            }
        }
        // ≥ 900px 视口不受预算影响，保持既有按比例取值。
        for (viewport, expected) in [(900.0, 380.0), (1000.0, 430.0), (1200.0, 530.0)] {
            assert_eq!(market_workspace_height(viewport, false), expected);
            assert_eq!(market_workspace_height(viewport, true), expected);
        }
        // 异常视口退化为最小工作区，且工作区不低于设计下限。
        assert_eq!(
            market_workspace_height(f32::NAN, false),
            MARKET_CHART_MIN_HEIGHT
        );
        assert!(market_workspace_height(500.0, true) >= MARKET_WORKSPACE_MIN_HEIGHT);
    }

    #[test]
    fn market_chart_height_tracks_viewport_and_enforces_minimum() {
        assert_eq!(market_chart_height(f32::NAN), MARKET_CHART_MIN_HEIGHT);
        assert_eq!(market_chart_height(f32::INFINITY), MARKET_CHART_MIN_HEIGHT);
        assert_eq!(market_chart_height(0.0), MARKET_CHART_MIN_HEIGHT);
        assert_eq!(market_chart_height(-10.0), MARKET_CHART_MIN_HEIGHT);
        // 760px 视口按比例低于最小高度，被保护到 336px；900px 起按比例增长。
        assert_eq!(market_chart_height(760.0), 336.0);
        assert_eq!(market_chart_height(900.0), 380.0);
        assert_eq!(market_chart_height(1000.0), 430.0);
        assert_eq!(market_chart_height(1200.0), 530.0);
        let heights: Vec<f32> = [760.0, 900.0, 1000.0, 1200.0, 1600.0]
            .into_iter()
            .map(market_chart_height)
            .collect();
        for window in heights.windows(2) {
            assert!(window[1] >= window[0]);
        }
        assert!(heights[4] > heights[1]);
    }

    #[test]
    fn minimum_chart_height_supports_indicators_at_760_and_900_viewports() {
        for viewport in [760.0_f32, 900.0_f32] {
            let workspace = market_chart_height(viewport);
            let body = chart_body_height(workspace).expect("minimum workspace produced chart body");
            let layout = chart_layout_with_indicators(body, true)
                .expect("minimum viewport layout should fit MACD/RSI sections");
            assert!(layout.main_height >= 40.0);
            assert_eq!(layout.time_axis_height, 18.0);
            assert!(layout.volume_section_height >= 36.0);
            assert!(layout.volume_section_height <= 54.0);
            assert!(layout.macd_section_height >= 36.0);
            assert!(layout.macd_section_height <= MACD_SECTION_HEIGHT);
            assert!(layout.rsi_section_height >= 36.0);
            assert!(layout.rsi_section_height <= RSI_SECTION_HEIGHT);
            let total = layout.main_height
                + layout.time_axis_height
                + layout.volume_section_height
                + layout.macd_section_height
                + layout.rsi_section_height;
            assert!((total - body).abs() < 1e-3);
        }
    }

    #[test]
    fn price_emphasis_and_trade_grouping_constants_meet_layout_contract() {
        #[allow(clippy::too_many_arguments)]
        fn check_layout_contract(
            ticker_latest: f32,
            ticker_other: f32,
            book_price: f32,
            book_level: f32,
            book_spread: f32,
            book_row_height: f32,
            percent_width: f32,
            param_gap: f32,
        ) {
            assert!(ticker_latest >= 20.0);
            assert!(
                ticker_latest >= ticker_other * 1.5,
                "ticker latest price must be at least 1.5x other value fonts"
            );
            assert!(book_price >= 20.0);
            assert!(book_price > 18.0);
            assert!(book_price > book_level);
            assert!(book_price > book_spread);
            assert!(book_row_height > 34.0);
            assert!(percent_width >= 36.0);
            assert!(percent_width <= 80.0);
            assert!(
                param_gap * 2.0 + 1.0 >= 8.0,
                "parameter groups should be separated by a divider and at least 6px on each side"
            );
        }
        check_layout_contract(
            TICKER_LATEST_PRICE_FONT_SIZE,
            TICKER_OTHER_VALUE_FONT_SIZE,
            ORDER_BOOK_PRICE_FONT_SIZE,
            ORDER_BOOK_LEVEL_FONT_SIZE,
            ORDER_BOOK_SPREAD_FONT_SIZE,
            ORDER_BOOK_PRICE_ROW_HEIGHT,
            TRADE_PERCENT_BUTTON_WIDTH,
            TRADE_PARAM_GROUP_GAP,
        );
        assert!(
            (TRADE_PANEL_MIN_HEIGHT..=TRADE_PANEL_MAX_HEIGHT).contains(&TRADE_PANEL_HEIGHT),
            "trade panel height {TRADE_PANEL_HEIGHT}px must stay within design range {TRADE_PANEL_MIN_HEIGHT}..={TRADE_PANEL_MAX_HEIGHT}px"
        );
        assert_eq!(order_book_visible_levels(336.0), 6);
        assert!(order_book_visible_levels(336.0) >= 5);
        let levels: Vec<usize> = (0..=40)
            .map(|step| order_book_visible_levels(300.0 + step as f32 * 10.0))
            .collect();
        assert!(levels.windows(2).all(|window| window[1] >= window[0]));
        assert!(
            levels
                .iter()
                .all(|levels| *levels <= ORDER_BOOK_MAX_VISIBLE_LEVELS)
        );
    }

    #[test]
    fn order_book_visible_levels_adapt_to_workspace_height() {
        assert_eq!(order_book_visible_levels(f32::NAN), 0);
        assert_eq!(order_book_visible_levels(f32::INFINITY), 0);
        assert_eq!(order_book_visible_levels(0.0), 0);
        assert_eq!(order_book_visible_levels(-10.0), 0);
        assert_eq!(order_book_visible_levels(336.0), 6);
        assert_eq!(order_book_visible_levels(390.0), 7);
        assert_eq!(order_book_visible_levels(430.0), 8);
        assert_eq!(
            order_book_visible_levels(760.0),
            ORDER_BOOK_MAX_VISIBLE_LEVELS
        );
        let levels: Vec<usize> = [336.0, 390.0, 430.0, 900.0]
            .into_iter()
            .map(order_book_visible_levels)
            .collect();
        assert!(levels.windows(2).all(|window| window[1] >= window[0]));
        assert!(levels[0] < ORDER_BOOK_MAX_VISIBLE_LEVELS);
    }

    #[test]
    fn scales_order_book_depth_bars_by_cumulative_quantity() {
        let levels = vec![
            ExchangeOrderBookLevel {
                price: Decimal::new(4590, 1),
                quantity: Decimal::new(10, 0),
            },
            ExchangeOrderBookLevel {
                price: Decimal::new(4591, 1),
                quantity: Decimal::new(30, 0),
            },
        ];
        let depths = cumulative_depths(&levels);
        assert_eq!(depths, vec![Decimal::new(10, 0), Decimal::new(40, 0)]);
        assert_eq!(depth_ratio(Decimal::new(10, 0), Decimal::new(40, 0)), 0.25);
        assert_eq!(depth_ratio(Decimal::new(1, 1), Decimal::new(40, 0)), 0.05);
        assert_eq!(depth_ratio(Decimal::ZERO, Decimal::new(40, 0)), 0.0);
        assert_eq!(depth_ratio(Decimal::new(10, 0), Decimal::ZERO), 0.0);
    }

    #[test]
    fn preserves_small_decimals_in_cumulative_order_book_display() {
        let levels = vec![
            ExchangeOrderBookLevel {
                price: Decimal::new(4590, 1),
                quantity: Decimal::new(1, 3),
            },
            ExchangeOrderBookLevel {
                price: Decimal::new(4591, 1),
                quantity: Decimal::new(3, 3),
            },
        ];
        let depths = cumulative_depths(&levels);
        assert_eq!(depths, vec![Decimal::new(1, 3), Decimal::new(4, 3)]);
        // 累计量不再固定两位小数，BTC 常见的 0.001/0.004 精度可正确展示。
        assert_eq!(compact_quantity(depths[0]), "0.001");
        assert_eq!(compact_quantity(depths[1]), "0.004");
    }

    #[test]
    fn preserves_eight_decimal_quantity_precision_in_order_book_display() {
        let levels = vec![
            ExchangeOrderBookLevel {
                price: Decimal::new(4590, 1),
                quantity: Decimal::new(1, 5),
            },
            ExchangeOrderBookLevel {
                price: Decimal::new(4591, 1),
                quantity: Decimal::new(2, 5),
            },
        ];
        let depths = cumulative_depths(&levels);
        assert_eq!(depths, vec![Decimal::new(1, 5), Decimal::new(3, 5)]);
        assert_eq!(compact_quantity(levels[0].quantity), "0.00001");
        assert_eq!(compact_quantity(depths[0]), "0.00001");
        assert_eq!(compact_quantity(depths[1]), "0.00003");
        assert_eq!(compact_quantity(Decimal::new(1234, 8)), "0.00001234");
        assert_eq!(compact_quantity(Decimal::new(100000000, 8)), "1");
        assert_eq!(compact_quantity(Decimal::ZERO), "0");
        // 其他展示仍保持原有的 4 位小数行为。
        assert_eq!(compact_number(Decimal::new(1234, 8)), "0");
        assert_eq!(compact_number(Decimal::new(123456, 4)), "12.3456");
    }

    #[test]
    fn listing_responses_only_apply_to_current_connection_generation() {
        assert!(should_apply_listing_response(true, 2, 2));
        // 账号切换后旧请求代次过期，即使新网关已重新注入也必须丢弃。
        assert!(!should_apply_listing_response(true, 3, 2));
        // 断开连接后网关为空，同样不得回写。
        assert!(!should_apply_listing_response(false, 2, 2));
    }

    #[test]
    fn bottom_tab_auto_load_only_triggers_for_disconnected_or_error_lists() {
        assert!(super::should_auto_load_bottom_list(
            &PanelStatus::Disconnected,
            true
        ));
        assert!(super::should_auto_load_bottom_list(
            &PanelStatus::Error("加载失败".to_owned()),
            true
        ));
        // 已就绪或正在加载的列表切换标签时不再自动请求。
        assert!(!super::should_auto_load_bottom_list(
            &PanelStatus::Ready,
            true
        ));
        assert!(!super::should_auto_load_bottom_list(
            &PanelStatus::Loading,
            true
        ));
        // 没有网关时任何状态都不触发请求。
        assert!(!super::should_auto_load_bottom_list(
            &PanelStatus::Disconnected,
            false
        ));
    }

    #[test]
    fn current_position_text_requires_ready_status_before_showing_zero() {
        let positions = sample_positions();
        assert_eq!(
            current_position_text(&PanelStatus::Ready, &positions, "BTC-USDT", "BTC"),
            "2 BTC"
        );
        assert_eq!(
            current_position_text(&PanelStatus::Loading, &positions, "BTC-USDT", "BTC"),
            "加载中"
        );
        assert_eq!(
            current_position_text(
                &PanelStatus::Error("网络错误".to_owned()),
                &positions,
                "BTC-USDT",
                "BTC"
            ),
            "--"
        );
        assert_eq!(
            current_position_text(&PanelStatus::Ready, &positions, "BNB-USDT", "BNB"),
            "0.00 BNB"
        );
    }

    #[test]
    fn fetches_all_position_pages_and_pending_orders() {
        struct MultiPageGateway;

        impl PositionGateway for MultiPageGateway {
            fn list_positions(
                &self,
                page: u32,
                _page_size: u32,
                _user_id: Option<Uuid>,
            ) -> Result<trade_contract::models::position::PositionPage, crate::gateway::GatewayError>
            {
                let mut items: Vec<PositionResponse> = serde_json::from_str(
                    r#"[{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","user_id":"00000000-0000-0000-0000-000000000000","symbol":"BTC-USDT","quantity":2,"avg_cost":"44000.00","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}]"#,
                )
                .expect("valid positions");
                if page == 2 {
                    items[0].symbol = "BNB-USDT".to_owned();
                } else if page > 2 {
                    items.clear();
                }
                Ok(trade_contract::models::position::PositionPage {
                    items,
                    page,
                    page_size: 20,
                    total: 2,
                })
            }

            fn create_position(
                &self,
                _request: trade_contract::models::position::CreatePositionRequest,
            ) -> Result<PositionResponse, crate::gateway::GatewayError> {
                unreachable!()
            }

            fn update_position(
                &self,
                _id: Uuid,
                _request: trade_contract::models::position::UpdatePositionRequest,
            ) -> Result<PositionResponse, crate::gateway::GatewayError> {
                unreachable!()
            }

            fn delete_position(&self, _id: Uuid) -> Result<(), crate::gateway::GatewayError> {
                unreachable!()
            }

            fn binance_positions(
                &self,
                _request: trade_contract::models::binance::BinanceAccountPositionsRequest,
            ) -> Result<
                trade_contract::models::binance::BinancePositionList,
                crate::gateway::GatewayError,
            > {
                unreachable!()
            }
        }

        impl OrderGateway for MultiPageGateway {
            fn list_orders(
                &self,
                page: u32,
                _page_size: u32,
                status: Option<OrderStatus>,
            ) -> Result<trade_contract::models::order::OrderPage, crate::gateway::GatewayError>
            {
                assert_eq!(status, Some(OrderStatus::Pending));
                let mut items = sample_orders();
                if page == 2 {
                    items[0].symbol = "BNB-USDT".to_owned();
                } else if page > 2 {
                    items.clear();
                }
                Ok(trade_contract::models::order::OrderPage {
                    items,
                    page,
                    page_size: 20,
                    total: 2,
                })
            }
        }

        let gateway = MultiPageGateway;
        let positions = fetch_all_positions(&gateway).expect("positions load");
        assert_eq!(positions.len(), 2);
        assert_eq!(positions[1].symbol, "BNB-USDT");

        let orders = fetch_all_pending_orders(&gateway).expect("orders load");
        assert_eq!(orders.len(), 2);
        assert_eq!(orders[1].symbol, "BNB-USDT");
    }

    #[test]
    fn maps_order_book_state_to_live_indicator() {
        let book = ExchangeOrderBook {
            exchange: "binance".to_owned(),
            symbol: "BTC-USDT".to_owned(),
            last_update_id: 1,
            bids: Vec::new(),
            asks: Vec::new(),
            updated_at: DateTime::from_timestamp(1_766_100_000, 0)
                .expect("valid order book timestamp"),
        };

        // 首次加载或切换交易对后尚未拿到快照：显示加载态而不是在线。
        assert_eq!(
            order_book_live_state(None, None),
            OrderBookLiveState::Loading
        );
        // 首次请求失败或刷新失败：显示错误态。
        assert_eq!(
            order_book_live_state(None, Some("网络错误")),
            OrderBookLiveState::Error
        );
        assert_eq!(
            order_book_live_state(Some(&book), Some("网络错误")),
            OrderBookLiveState::Error
        );
        // 已拿到快照且无错误：显示在线态。
        assert_eq!(
            order_book_live_state(Some(&book), None),
            OrderBookLiveState::Ready
        );
    }

    #[test]
    fn maps_ticker_bar_status_from_ticker_and_order_book() {
        let ticker = sample_ticker();
        let book = sample_order_book();

        // 行情与订单簿均就绪且无错误：显示实时。
        assert_eq!(
            ticker_bar_status(Some(&ticker), None, Some(&book), None),
            TickerBarStatus::Ready
        );
        // 任一数据源未就绪：显示连接中。
        assert_eq!(
            ticker_bar_status(None, None, Some(&book), None),
            TickerBarStatus::Loading
        );
        assert_eq!(
            ticker_bar_status(Some(&ticker), None, None, None),
            TickerBarStatus::Loading
        );
        assert_eq!(
            ticker_bar_status(None, None, None, None),
            TickerBarStatus::Loading
        );
        // 首次 ticker 失败但订单簿正常：不得显示实时。
        assert_eq!(
            ticker_bar_status(None, Some("网络错误"), Some(&book), None),
            TickerBarStatus::Error
        );
        // 刷新失败仍保留旧 ticker 与订单簿：不得显示实时。
        assert_eq!(
            ticker_bar_status(Some(&ticker), Some("刷新失败"), Some(&book), None),
            TickerBarStatus::Error
        );
        // 订单簿失败即使 ticker 正常：整条行情标记异常。
        assert_eq!(
            ticker_bar_status(Some(&ticker), None, Some(&book), Some("盘口失败")),
            TickerBarStatus::Error
        );
        assert_eq!(
            ticker_bar_status(Some(&ticker), None, None, Some("盘口失败")),
            TickerBarStatus::Error
        );
    }

    #[test]
    fn formats_change_percent_with_signed_tones_and_neutral_zero() {
        assert_eq!(
            format_change_percent(Decimal::new(2752, 3)),
            ("+2.752%".to_owned(), ChangeTone::Bullish)
        );
        assert_eq!(
            format_change_percent(Decimal::new(1, 2)),
            ("+0.01%".to_owned(), ChangeTone::Bullish)
        );
        assert_eq!(
            format_change_percent(Decimal::new(-2752, 3)),
            ("-2.752%".to_owned(), ChangeTone::Bearish)
        );
        assert_eq!(
            format_change_percent(Decimal::ZERO),
            ("0%".to_owned(), ChangeTone::Neutral)
        );
        let negative_zero: Decimal = "-0.00".parse().expect("valid negative zero decimal");
        assert_eq!(
            format_change_percent(negative_zero),
            ("0%".to_owned(), ChangeTone::Neutral)
        );
    }

    #[test]
    fn maps_ticker_state_to_banner_variants() {
        // 已连接但首次请求尚未返回时显示“正在获取”。
        assert_eq!(ticker_banner(None, None), TickerBanner::Loading);
        // 首次请求失败时进入失败态，错误文案由页眉通知条统一展示。
        assert_eq!(ticker_banner(None, Some("网络错误")), TickerBanner::Failed);

        let ticker = sample_ticker();
        assert_eq!(
            ticker_banner(Some(&ticker), None),
            TickerBanner::Ready(&ticker)
        );
        // 已拿到快照后刷新失败：保留上次价格展示，不重复拼接错误提示。
        assert_eq!(
            ticker_banner(Some(&ticker), Some("行情源暂时不可用，请稍后重试")),
            TickerBanner::Ready(&ticker)
        );
    }

    #[test]
    fn aggregates_unique_exchange_alert_messages() {
        assert_eq!(exchange_alert_message([None, None, None]), None);
        assert_eq!(exchange_alert_message([Some("  "), Some(""), None]), None);
        assert_eq!(
            exchange_alert_message([Some(" 行情源不可用 "), Some("行情源不可用"), None]),
            Some("行情源不可用".to_owned())
        );
        assert_eq!(
            exchange_alert_message([Some("ticker 失败"), Some("kline 失败"), Some("depth 失败")]),
            Some("ticker 失败；kline 失败；depth 失败".to_owned())
        );
    }

    #[test]
    fn dismissed_alert_hides_only_matching_message() {
        assert_eq!(visible_exchange_alert(Some("A"), None), Some("A"));
        assert_eq!(visible_exchange_alert(Some("A"), Some("A")), None);
        // 错误文案变化时重新提醒。
        assert_eq!(visible_exchange_alert(Some("B"), Some("A")), Some("B"));
        assert_eq!(visible_exchange_alert(None, Some("A")), None);
    }

    #[test]
    fn default_trade_price_uses_bid_ask_and_falls_back_to_ticker() {
        let book = sample_order_book();
        let ticker = sample_ticker();
        assert_eq!(
            default_trade_price(TradeSide::Buy, Some(&book), Some(&ticker)),
            Some("44300.00".parse().expect("valid bid"))
        );
        assert_eq!(
            default_trade_price(TradeSide::Sell, Some(&book), Some(&ticker)),
            Some("44310.00".parse().expect("valid ask"))
        );
        assert_eq!(
            default_trade_price(TradeSide::Buy, None, Some(&ticker)),
            Some(ticker.price)
        );
        assert_eq!(
            default_trade_price(TradeSide::Sell, None, Some(&ticker)),
            Some(ticker.price)
        );
        let empty_book = ExchangeOrderBook {
            exchange: "binance".to_owned(),
            symbol: "BTC-USDT".to_owned(),
            last_update_id: 1,
            bids: Vec::new(),
            asks: Vec::new(),
            updated_at: DateTime::from_timestamp(1_766_100_000, 0)
                .expect("valid order book timestamp"),
        };
        assert_eq!(
            default_trade_price(TradeSide::Buy, Some(&empty_book), Some(&ticker)),
            Some(ticker.price)
        );
        assert_eq!(default_trade_price(TradeSide::Buy, None, None), None);
        assert_eq!(default_trade_price(TradeSide::Sell, None, None), None);
    }

    #[test]
    fn formats_trade_order_value_for_limit_market_and_invalid_input() {
        let ticker = sample_ticker();
        let book = sample_order_book();
        assert_eq!(
            trade_order_value_text(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "44300",
                "2",
                Some(&book),
                Some(&ticker),
            ),
            "88600.00 USDT"
        );
        assert_eq!(
            trade_order_value_text(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "",
                "2",
                Some(&book),
                Some(&ticker),
            ),
            "0.00 USDT"
        );
        assert_eq!(
            trade_order_value_text(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "abc",
                "2",
                Some(&book),
                Some(&ticker),
            ),
            "0.00 USDT"
        );
        assert_eq!(
            trade_order_value_text(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "44300",
                "0",
                Some(&book),
                Some(&ticker),
            ),
            "0.00 USDT"
        );
        assert_eq!(
            trade_order_value_text(
                TradeOrderType::Market,
                TradeSide::Buy,
                "市价",
                "2",
                Some(&book),
                Some(&ticker),
            ),
            "88600.00 USDT"
        );
        assert_eq!(
            trade_order_value_text(
                TradeOrderType::Market,
                TradeSide::Sell,
                "市价",
                "1.5",
                Some(&book),
                Some(&ticker),
            ),
            "66465.00 USDT"
        );
        assert_eq!(
            trade_order_value_text(
                TradeOrderType::Market,
                TradeSide::Sell,
                "市价",
                "1.5",
                None,
                None,
            ),
            "0.00 USDT"
        );
    }

    #[test]
    fn trade_order_value_overflow_falls_back_to_zero() {
        let ticker = sample_ticker();
        let book = sample_order_book();
        assert_eq!(
            trade_order_value_text(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "9999999999999999999999999999",
                "100",
                Some(&book),
                Some(&ticker),
            ),
            "0.00 USDT"
        );
        assert_eq!(
            trade_order_value_text(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "44300",
                "9999999999999999999999999999",
                Some(&book),
                Some(&ticker),
            ),
            "0.00 USDT"
        );
    }

    #[test]
    fn trade_order_price_resolves_limit_input_and_market_default() {
        let ticker = sample_ticker();
        let book = sample_order_book();
        assert_eq!(
            trade_order_price(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "123.45",
                Some(&book),
                Some(&ticker),
            ),
            Some("123.45".parse().expect("valid price"))
        );
        assert_eq!(
            trade_order_price(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "",
                Some(&book),
                Some(&ticker),
            ),
            None
        );
        assert_eq!(
            trade_order_price(
                TradeOrderType::Market,
                TradeSide::Buy,
                "999",
                Some(&book),
                Some(&ticker),
            ),
            Some("44300.00".parse().expect("valid bid"))
        );
        assert_eq!(
            trade_order_price(
                TradeOrderType::Market,
                TradeSide::Sell,
                "市价",
                Some(&book),
                Some(&ticker),
            ),
            Some("44310.00".parse().expect("valid ask"))
        );
        assert_eq!(
            trade_order_price(TradeOrderType::Market, TradeSide::Buy, "市价", None, None,),
            None
        );
    }

    #[test]
    fn formats_trade_estimated_fee_for_limit_market_and_invalid_input() {
        let ticker = sample_ticker();
        let book = sample_order_book();
        assert_eq!(
            trade_estimated_fee_text(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "44300",
                "10",
                Some(&book),
                Some(&ticker),
            ),
            "443.00 USDT"
        );
        assert_eq!(
            trade_estimated_fee_text(
                TradeOrderType::Market,
                TradeSide::Sell,
                "市价",
                "2",
                Some(&book),
                Some(&ticker),
            ),
            "88.62 USDT"
        );
        assert_eq!(
            trade_estimated_fee_text(
                TradeOrderType::Market,
                TradeSide::Buy,
                "市价",
                "1",
                Some(&book),
                Some(&ticker),
            ),
            "44.30 USDT"
        );
        for (price, quantity) in [("", "2"), ("abc", "2"), ("44300", "0"), ("44300", "abc")] {
            assert_eq!(
                trade_estimated_fee_text(
                    TradeOrderType::Limit,
                    TradeSide::Buy,
                    price,
                    quantity,
                    Some(&book),
                    Some(&ticker),
                ),
                "0.00 USDT"
            );
        }
        assert_eq!(
            trade_estimated_fee_text(
                TradeOrderType::Market,
                TradeSide::Buy,
                "市价",
                "1",
                None,
                None,
            ),
            "0.00 USDT"
        );
        assert_eq!(
            trade_estimated_fee_text(
                TradeOrderType::Limit,
                TradeSide::Buy,
                "9999999999999999999999999999",
                "100",
                Some(&book),
                Some(&ticker),
            ),
            "0.00 USDT"
        );
    }

    #[test]
    fn trade_max_buy_quantity_divides_available_by_valid_price() {
        let decimal = |value: &str| value.parse::<Decimal>().expect("valid decimal");
        assert_eq!(
            trade_max_buy_quantity(Some(decimal("1000")), Some(decimal("100"))),
            Some(decimal("10"))
        );
        assert_eq!(
            trade_max_buy_quantity(Some(decimal("1000")), Some(decimal("0"))),
            None
        );
        assert_eq!(
            trade_max_buy_quantity(Some(decimal("1000")), Some(decimal("-100"))),
            None
        );
        assert_eq!(trade_max_buy_quantity(Some(decimal("1000")), None), None);
        assert_eq!(trade_max_buy_quantity(None, Some(decimal("100"))), None);
        assert_eq!(
            trade_max_buy_quantity(Some(decimal("0")), Some(decimal("100"))),
            None
        );
        assert_eq!(
            trade_max_buy_quantity(Some(decimal("-1")), Some(decimal("100"))),
            None
        );
        assert_eq!(
            trade_max_buy_quantity(Some(Decimal::MAX), Some(Decimal::new(1, 28))),
            None
        );
    }

    #[test]
    fn trade_order_type_labels_keep_only_limit_and_market() {
        assert_eq!(TradeOrderType::Limit.label(), "限价单");
        assert_eq!(TradeOrderType::Market.label(), "市价单");
        assert_eq!(
            TradeOrderType::from_label("限价单"),
            Some(TradeOrderType::Limit)
        );
        assert_eq!(
            TradeOrderType::from_label("市价单"),
            Some(TradeOrderType::Market)
        );
        assert_eq!(TradeOrderType::from_label("现价单"), None);
    }

    #[test]
    fn maps_order_and_position_labels() {
        assert_eq!(order_side_label(OrderSide::Buy), "买入");
        assert_eq!(order_side_label(OrderSide::Sell), "卖出");
        assert_eq!(order_status_label(OrderStatus::Pending), "待成交");
        assert_eq!(order_status_label(OrderStatus::Filled), "已成交");
        assert_eq!(order_status_label(OrderStatus::Cancelled), "已撤单");
        assert_eq!(position_direction(3), "多");
        assert_eq!(position_direction(-2), "空");
        assert_eq!(position_direction(0), "平");
    }

    #[test]
    #[cfg_attr(
        target_os = "windows",
        ignore = "gpui_platform_windows cannot open windows while headless (no graphics/text backend)"
    )]
    fn headless_runtime_covers_height_feedback_resize_and_chart_states() {
        const SCENARIO_NAME: &str =
            "ui::market::tests::headless_runtime_covers_height_feedback_resize_and_chart_states";

        if std::env::var(HEADLESS_RUNTIME_SCENARIO).as_deref() == Ok(SCENARIO_NAME) {
            let outcome = Rc::new(RefCell::new(None));
            let outcome_for_app = outcome.clone();
            gpui_kit::platform::headless()
                .with_assets(gpui_kit::assets::Assets)
                .with_quit_mode(QuitMode::Explicit)
                .run(move |cx| {
                    gpui_kit::init(cx);
                    crate::ui::theme::apply_dark_theme(cx);
                    cx.spawn(async move |cx| {
                        let result = run_headless_chart_matrix(cx).await;
                        *outcome_for_app.borrow_mut() = Some(result);
                        cx.update(|cx| cx.quit());
                    })
                    .detach();
                });
            let result = outcome
                .borrow_mut()
                .take()
                .unwrap_or_else(|| Err("headless runtime scenario did not complete".to_owned()));
            result.unwrap();
            return;
        }

        let output = Command::new(std::env::current_exe().expect("current test executable"))
            .args(["--exact", SCENARIO_NAME, "--nocapture"])
            .env(HEADLESS_RUNTIME_SCENARIO, SCENARIO_NAME)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .expect("run headless GPUI runtime scenario");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "headless runtime scenario failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
    }
}
