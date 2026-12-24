//! 行情报价面板。
//!
//! 顶部展示币安交易所的实时行情（默认 `BTC-USDT`，每 5 秒自动刷新）以及
//! `BTC-USDT` 的分时图与 1 分钟、5 分钟和 1 小时 K 线图，下方展示分页行情列表，支持
//! 新建、编辑和删除报价。所有网络调用均通过 [`Context::spawn`] 在后台执行器
//! 中运行。

mod chart;
mod indicators;
mod table;

use std::{cell::Cell, rc::Rc, str::FromStr, sync::Arc, time::Duration};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::table::TableState;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive as _;
use uuid::Uuid;

use trade_contract::models::market::{
    CreateMarketQuoteRequest, ExchangeKlineSeries, ExchangeOrderBook, ExchangeOrderBookLevel,
    ExchangeTicker, UpdateMarketQuoteRequest,
};
use trade_domain::models::market::{ExchangeMarket, KlineInterval};

use crate::gateway::MarketGateway;
use crate::ui::PanelStatus;
use crate::ui::table::{PaginationState, paginated_table, pagination_controls};
use chart::{
    CANDLE_SLOT_WIDTH, CandlePalette, CandlePlot, KLINE_RIGHT_GUTTER_RATIO, MACD_DEA_COLOR,
    MACD_DIF_COLOR, RSI_COLOR, build_intraday_points, kline_axis_label, kline_plot_width,
    kline_price, kline_tick_margin, paint_candles, paint_intraday, paint_intraday_volume,
    paint_macd, paint_rsi, paint_volume,
};
use indicators::{MacdSeries, RsiSeries};
use table::MarketRows;

const PAGE_SIZE: u32 = 10;
/// 行情页默认展示的交易所交易对。
const TICKER_SYMBOL: &str = "BTC-USDT";
/// 实时行情自动刷新间隔，避免过于频繁地消耗外部行情源配额。
const TICKER_REFRESH_INTERVAL: Duration = Duration::from_secs(2);
/// 分时图最新价光点动画帧间隔。
const INTRADAY_PULSE_INTERVAL: Duration = Duration::from_millis(400);
/// 行情页默认展示的 K 线周期。
const KLINE_INTERVALS: [KlineInterval; 3] = [
    KlineInterval::OneMinute,
    KlineInterval::FiveMinutes,
    KlineInterval::OneHour,
];
/// 每个周期默认拉取的 K 线根数。
const KLINE_LIMIT: u32 = 500;
/// 盘口默认拉取档位（单边）。
const ORDER_BOOK_LIMIT: u32 = 20;
/// 盘口刷新间隔，保持接近实时的盘口体验。
const ORDER_BOOK_REFRESH_INTERVAL: Duration = Duration::from_secs(1);
/// 盘口每侧展示档位。
const ORDER_BOOK_VISIBLE_LEVELS: usize = 10;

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

/// 单个 K 线周期的加载状态。
struct KlineState {
    interval: KlineInterval,
    series: Option<ExchangeKlineSeries>,
    error: Option<String>,
}

/// 图表顶部的视图标签：分时图或某个 K 线周期。
#[derive(Clone, Copy, PartialEq, Eq)]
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
            Self::Kline(interval) => interval.label(),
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
    /// 最近一次成功的快照；`stale_error` 是刷新失败提示，仍保留上次价格。
    Ready {
        ticker: &'a ExchangeTicker,
        stale_error: Option<&'a str>,
    },
    /// 尚无成功快照，展示失败原因。
    Failed(&'a str),
}

/// 把面板当前状态映射为行情条展示内容。
fn ticker_banner<'a>(
    ticker: Option<&'a ExchangeTicker>,
    error: Option<&'a str>,
) -> TickerBanner<'a> {
    match (ticker, error) {
        (Some(ticker), stale_error) => TickerBanner::Ready {
            ticker,
            stale_error,
        },
        (None, Some(error)) => TickerBanner::Failed(error),
        (None, None) => TickerBanner::Loading,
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
    /// 当前鼠标悬停的 K 线索引（相对当前周期序列）。
    hovered_kline: Option<usize>,
    /// 最近一次拉取到的盘口快照。
    order_book: Option<ExchangeOrderBook>,
    /// 盘口拉取失败提示。
    order_book_error: Option<String>,
    /// 刷新循环代号；重新连接时递增，使旧循环自然退出。
    ticker_generation: u64,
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
            hovered_kline: None,
            order_book: None,
            order_book_error: None,
            ticker_generation: 0,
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
        for kline in &mut self.klines {
            kline.reset();
        }
        if self.exchange_gateway.is_some() {
            self.start_ticker_refresh(generation, cx);
            self.start_order_book_refresh(generation, cx);
            self.start_intraday_pulse(generation, cx);
        }
        cx.notify();
    }

    /// 切换当前市场交易对并重新开始行情刷新。
    pub fn select_market_symbol(&mut self, option: MarketSymbolOption, cx: &mut Context<Self>) {
        if self.market_symbol == option.symbol && self.display_symbol == option.display {
            return;
        }
        self.market_symbol = option.symbol;
        self.display_symbol = option.display;
        let gateway = self.exchange_gateway.clone();
        self.set_exchange_gateway(gateway, cx);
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

    /// 渲染顶部交易所实时行情条。
    ///
    /// 只在有交易所行情网关时渲染（见 [`Self::render`]），因此这里不会出现
    /// “没有行情源却一直提示加载中”的假象。
    fn ticker_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let label = format!("{} · {}", self.venue_label, self.display_symbol);
        let mut bar = h_flex()
            .gap_3()
            .items_center()
            .child(div().text_sm().child(label));

        match ticker_banner(self.ticker.as_ref(), self.ticker_error.as_deref()) {
            TickerBanner::Ready {
                ticker,
                stale_error,
            } => {
                let rising = !ticker.change_percent.is_sign_negative();
                let change_color = if rising {
                    cx.theme().chart_bullish
                } else {
                    cx.theme().chart_bearish
                };
                bar = bar
                    .child(div().text_lg().child(ticker.price.to_string()))
                    .child(
                        div()
                            .text_sm()
                            .text_color(change_color)
                            .child(format!("{}%", ticker.change_percent)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "更新于 {} UTC",
                                ticker.updated_at.format("%H:%M:%S")
                            )),
                    );
                if let Some(error) = stale_error {
                    bar = bar.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().danger_foreground)
                            .child(format!("刷新失败：{error}")),
                    );
                }
            }
            TickerBanner::Failed(error) => {
                bar = bar.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger_foreground)
                        .child(error.to_owned()),
                );
            }
            TickerBanner::Loading => {
                bar = bar.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("正在获取实时行情..."),
                );
            }
        }

        bar
    }

    /// 渲染 `BTC-USDT` 的 K 线图（类似长桥行情：单张大图 + 周期切换）。
    fn kline_chart(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_interval = self.chart_tab.interval();
        let state = self
            .klines
            .iter()
            .find(|state| state.interval == active_interval);

        let mut tabs = h_flex().gap_1().items_center();
        let tab_options = [
            ChartTab::Intraday,
            ChartTab::Kline(KlineInterval::OneMinute),
            ChartTab::Kline(KlineInterval::FiveMinutes),
            ChartTab::Kline(KlineInterval::OneHour),
        ];
        for (index, tab) in tab_options.into_iter().enumerate() {
            let selected = tab == self.chart_tab;
            let mut button = Button::new(("kline-tab", index)).small().label(tab.label());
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

        let mut symbol_tabs = h_flex().gap_1().items_center();
        if self.symbol_options.len() > 1 {
            for (index, option) in self.symbol_options.iter().copied().enumerate() {
                let active = self.market_symbol == option.symbol;
                let mut button = Button::new(("market-symbol", index))
                    .small()
                    .label(option.display);
                button = if active {
                    button.primary()
                } else {
                    button.ghost()
                };
                symbol_tabs = symbol_tabs.child(button.on_click(cx.listener(
                    move |panel, _: &ClickEvent, _: &mut Window, cx| {
                        panel.select_market_symbol(option, cx);
                    },
                )));
            }
        }
        let mut header = v_flex().w_full().gap_1().child(
            h_flex()
                .w_full()
                .gap_3()
                .items_center()
                .child(
                    div()
                        .text_sm()
                        .child(format!("{} · {}", self.venue_label, self.display_symbol)),
                )
                .child(symbol_tabs)
                .child(tabs),
        );
        if let Some(series) = state.and_then(|state| state.series.as_ref()) {
            if self.chart_tab == ChartTab::Intraday && !series.items.is_empty() {
                let points = build_intraday_points(&series.items);
                let selected_index = self
                    .hovered_kline
                    .filter(|index| *index < series.items.len())
                    .unwrap_or(series.items.len() - 1);
                let kline = &series.items[selected_index];
                let point = points[selected_index];
                let baseline = kline_price(series.items[0].open);
                let pct = if baseline > 0.0 {
                    (point.close - baseline) / baseline * 100.0
                } else {
                    0.0
                };
                let change_color = if pct >= 0.0 {
                    cx.theme().chart_bullish
                } else {
                    cx.theme().chart_bearish
                };
                let row = h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .text_xs()
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(kline.open_time.format("%m-%d %H:%M").to_string()),
                    )
                    .child(kline_stat("价", format!("{:.4}", point.close), cx))
                    .child(kline_stat("均", format!("{:.4}", point.average), cx))
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(div().text_color(cx.theme().muted_foreground).child("涨跌"))
                            .child(div().text_color(change_color).child(format!("{pct:+.2}%"))),
                    )
                    .child(kline_stat("量", compact_number(kline.volume), cx));
                header = header.child(row);
            } else {
                let stats = if let Some(kline) =
                    self.hovered_kline.and_then(|index| series.items.get(index))
                {
                    Some((
                        Some(format!("{}", kline.open_time.format("%m-%d %H:%M"))),
                        kline,
                    ))
                } else {
                    series.items.last().map(|kline| (None, kline))
                };
                if let Some((time_label, kline)) = stats {
                    let mut row = h_flex().w_full().gap_3().items_center().text_xs();
                    if let Some(time_label) = time_label {
                        row = row.child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .child(time_label),
                        );
                    }
                    row = row
                        .child(kline_stat("开", kline.open.to_string(), cx))
                        .child(kline_stat("高", kline.high.to_string(), cx))
                        .child(kline_stat("低", kline.low.to_string(), cx))
                        .child(kline_stat("收", kline.close.to_string(), cx))
                        .child(kline_stat("量", compact_number(kline.volume), cx));
                    header = header.child(row);
                }
            }
        }

        let body = match state.map(|state| (&state.series, &state.error)) {
            Some((Some(series), _)) if !series.items.is_empty() => {
                if self.chart_tab == ChartTab::Intraday {
                    let points = Rc::new(build_intraday_points(&series.items));
                    let baseline = series.items.first().map(|kline| kline_price(kline.open));
                    let hover_index = self.hovered_kline.filter(|index| *index < points.len());
                    let volume_label = compact_number(
                        series.items[hover_index.unwrap_or(series.items.len() - 1)].volume,
                    );
                    let price_points = points.clone();
                    let volume_points = points;
                    let plot_slot = self.chart_plot.clone();
                    let mut grid = cx.theme().muted_foreground;
                    grid.a = 0.22;
                    let mut crosshair = cx.theme().muted_foreground;
                    crosshair.a = 0.45;
                    let axis_color = cx.theme().muted_foreground;
                    let border = cx.theme().border;
                    let palette = CandlePalette {
                        bullish: cx.theme().chart_bullish,
                        bearish: cx.theme().chart_bearish,
                        grid,
                        crosshair,
                        dif: rgb(MACD_DIF_COLOR).into(),
                        dea: rgb(MACD_DEA_COLOR).into(),
                        rsi: rgb(RSI_COLOR).into(),
                    };

                    // 分时图横轴按等宽时间轴展示 5 个时间标签，并与 K 线一样在
                    // 右侧保留相同比例的留白。
                    let label_count = series.items.len().min(5);
                    let mut labels = h_flex()
                        .w(relative(1.0 - KLINE_RIGHT_GUTTER_RATIO))
                        .justify_between()
                        .items_center();
                    for slot in 0..label_count {
                        let index = if label_count <= 1 {
                            0
                        } else {
                            slot * (series.items.len() - 1) / (label_count - 1)
                        };
                        labels = labels.child(
                            div().child(series.items[index].open_time.format("%H:%M").to_string()),
                        );
                    }
                    let axis_row = h_flex()
                        .w_full()
                        .items_center()
                        .text_xs()
                        .text_color(axis_color)
                        .child(labels)
                        .child(
                            div()
                                .w(relative(KLINE_RIGHT_GUTTER_RATIO))
                                .flex_none()
                                .child(""),
                        );

                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .gap_1()
                        .on_mouse_move(cx.listener(|panel, event: &MouseMoveEvent, _window, cx| {
                            let total = panel
                                .klines
                                .iter()
                                .find(|state| state.interval == panel.chart_tab.interval())
                                .and_then(|state| state.series.as_ref())
                                .map_or(0, |series| series.items.len());
                            let index = panel
                                .chart_plot
                                .get()
                                .hover_index_even(event.position.x.as_f32(), total);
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
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .gap_0()
                                .child(
                                    div().flex_1().min_h_0().w_full().child(
                                        canvas(
                                            move |bounds, _, _| {
                                                plot_slot.set(CandlePlot::from_bounds(&bounds));
                                            },
                                            move |bounds, (), window, cx| {
                                                paint_intraday(
                                                    &bounds,
                                                    price_points.as_slice(),
                                                    baseline,
                                                    palette,
                                                    hover_index,
                                                    window,
                                                    cx,
                                                );
                                            },
                                        )
                                        .size_full(),
                                    ),
                                )
                                .child(axis_row),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_0()
                                .pt_2()
                                .border_t_1()
                                .border_color(border)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .text_xs()
                                        .text_color(axis_color)
                                        .child("成交量")
                                        .child(volume_label),
                                )
                                .child(
                                    div().h(px(54.)).w_full().child(
                                        canvas(
                                            |_, _, _| (),
                                            move |bounds, (), window, _| {
                                                paint_intraday_volume(
                                                    &bounds,
                                                    volume_points.as_slice(),
                                                    palette,
                                                    hover_index,
                                                    window,
                                                );
                                            },
                                        )
                                        .size_full(),
                                    ),
                                ),
                        )
                        .into_any_element()
                } else {
                    let interval = active_interval;
                    let bullish = cx.theme().chart_bullish;
                    let bearish = cx.theme().chart_bearish;
                    let mut grid = cx.theme().muted_foreground;
                    grid.a = 0.22;
                    let mut crosshair = cx.theme().muted_foreground;
                    crosshair.a = 0.45;
                    let axis_color = cx.theme().muted_foreground;
                    let border = cx.theme().border;
                    let palette = CandlePalette {
                        bullish,
                        bearish,
                        grid,
                        crosshair,
                        dif: rgb(MACD_DIF_COLOR).into(),
                        dea: rgb(MACD_DEA_COLOR).into(),
                        rsi: rgb(RSI_COLOR).into(),
                    };
                    let hover_index = self.hovered_kline;
                    let plot_slot = self.chart_plot.clone();

                    let macd = MacdSeries::from_klines(&series.items);
                    let rsi = RsiSeries::from_klines(&series.items);
                    let selected_index = hover_index
                        .filter(|index| *index < series.items.len())
                        .unwrap_or(series.items.len() - 1);
                    let volume_text = series.items[selected_index].volume.to_string();
                    let (dif_text, dea_text, hist_text, histogram) = if selected_index < macd.len()
                    {
                        (
                            format!("{:.4}", macd.dif[selected_index]),
                            format!("{:.4}", macd.dea[selected_index]),
                            format!("{:.4}", macd.histogram[selected_index]),
                            macd.histogram[selected_index],
                        )
                    } else {
                        (
                            "0.0000".to_owned(),
                            "0.0000".to_owned(),
                            "0.0000".to_owned(),
                            0.0,
                        )
                    };
                    let histogram_color = if histogram >= 0.0 { bullish } else { bearish };
                    let rsi_text = if selected_index < rsi.len() {
                        format!("{:.2}", rsi.values[selected_index])
                    } else {
                        "50.00".to_owned()
                    };

                    // 用窗口宽度估算 K 线卡片内的绘图宽度，仅用于决定时间轴要渲染
                    // 多少个固定宽度单元格；画布内仍按真实 bounds 计算。
                    let viewport_width = window.viewport_size().width.as_f32();
                    let estimated_canvas_width = (viewport_width - 570.0).max(CANDLE_SLOT_WIDTH);
                    let estimated_plot_width = kline_plot_width(estimated_canvas_width);
                    let visible_hint = ((estimated_plot_width / CANDLE_SLOT_WIDTH).floor()
                        as usize)
                        .clamp(1, series.items.len());
                    let render_cells = (visible_hint + 2).min(series.items.len());
                    let start = series.items.len() - render_cells;
                    let margin = kline_tick_margin(interval, visible_hint);

                    // 时间轴与固定宽度蜡烛一一对应，靠右对齐并裁掉左侧超出部分。
                    let mut axis_row = h_flex()
                        .w_full()
                        .justify_end()
                        .overflow_hidden()
                        .items_center()
                        .text_xs()
                        .text_color(axis_color);
                    for (offset, kline) in series.items[start..].iter().enumerate() {
                        let index = start + offset;
                        let mut cell = div()
                            .w(px(CANDLE_SLOT_WIDTH))
                            .flex_none()
                            .flex()
                            .justify_center();
                        if (series.items.len() - 1 - index) % margin == 0 {
                            cell = cell.child(kline_axis_label(interval, kline.open_time));
                        }
                        axis_row = axis_row.child(cell);
                    }
                    // 与画布右侧留白保持一致，时间轴不贴着卡片右边缘。
                    axis_row = axis_row.child(
                        div()
                            .w(relative(KLINE_RIGHT_GUTTER_RATIO))
                            .flex_none()
                            .child(""),
                    );

                    let chart_items = Rc::new(series.items.clone());
                    let macd_series = Rc::new(macd);
                    let rsi_series = Rc::new(rsi);
                    let main_items = chart_items.clone();
                    let volume_items = chart_items.clone();
                    let macd_items = macd_series;
                    let rsi_items = rsi_series;

                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .gap_1()
                        .on_mouse_move(cx.listener(|panel, event: &MouseMoveEvent, _window, cx| {
                            let total = panel
                                .klines
                                .iter()
                                .find(|state| state.interval == panel.chart_tab.interval())
                                .and_then(|state| state.series.as_ref())
                                .map_or(0, |series| series.items.len());
                            let index = panel
                                .chart_plot
                                .get()
                                .hover_index(event.position.x.as_f32(), total);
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
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .gap_0()
                                .child(
                                    div().flex_1().min_h_0().w_full().child(
                                        canvas(
                                            move |bounds, _, _| {
                                                plot_slot.set(CandlePlot::from_bounds(&bounds));
                                            },
                                            move |bounds, (), window, cx| {
                                                paint_candles(
                                                    &bounds,
                                                    main_items.as_slice(),
                                                    interval,
                                                    palette,
                                                    hover_index,
                                                    window,
                                                    cx,
                                                );
                                            },
                                        )
                                        .size_full(),
                                    ),
                                )
                                .child(axis_row),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_0()
                                .pt_2()
                                .border_t_1()
                                .border_color(border)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .text_xs()
                                        .text_color(axis_color)
                                        .child("成交量")
                                        .child(volume_text),
                                )
                                .child(
                                    div().h(px(54.)).w_full().child(
                                        canvas(
                                            |_, _, _| (),
                                            move |bounds, (), window, _| {
                                                paint_volume(
                                                    &bounds,
                                                    volume_items.as_slice(),
                                                    interval,
                                                    palette,
                                                    hover_index,
                                                    window,
                                                );
                                            },
                                        )
                                        .size_full(),
                                    ),
                                ),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_0()
                                .pt_2()
                                .border_t_1()
                                .border_color(border)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .text_xs()
                                        .child(div().text_color(axis_color).child("MACD(12,26,9)"))
                                        .child(
                                            div()
                                                .text_color(palette.dif)
                                                .child(format!("DIF {dif_text}")),
                                        )
                                        .child(
                                            div()
                                                .text_color(palette.dea)
                                                .child(format!("DEA {dea_text}")),
                                        )
                                        .child(
                                            div()
                                                .text_color(histogram_color)
                                                .child(format!("MACD {hist_text}")),
                                        ),
                                )
                                .child(
                                    div().h(px(78.)).w_full().child(
                                        canvas(
                                            |_, _, _| (),
                                            move |bounds, (), window, _| {
                                                paint_macd(
                                                    &bounds,
                                                    macd_items.as_ref(),
                                                    interval,
                                                    palette,
                                                    hover_index,
                                                    window,
                                                );
                                            },
                                        )
                                        .size_full(),
                                    ),
                                ),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_0()
                                .pt_2()
                                .border_t_1()
                                .border_color(border)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .text_xs()
                                        .child(div().text_color(axis_color).child("RSI(14)"))
                                        .child(
                                            div()
                                                .text_color(palette.rsi)
                                                .child(format!("RSI {rsi_text}")),
                                        ),
                                )
                                .child(
                                    div().h(px(78.)).w_full().child(
                                        canvas(
                                            |_, _, _| (),
                                            move |bounds, (), window, _| {
                                                paint_rsi(
                                                    &bounds,
                                                    rsi_items.as_ref(),
                                                    interval,
                                                    palette,
                                                    hover_index,
                                                    window,
                                                );
                                            },
                                        )
                                        .size_full(),
                                    ),
                                ),
                        )
                        .into_any_element()
                }
            }
            Some((_, Some(error))) => placeholder_text(error.clone(), cx.theme().danger_foreground),
            _ => placeholder_text("正在获取行情图...".to_owned(), cx.theme().muted_foreground),
        };

        let mut card = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_2()
            .p_3()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .child(header)
            .child(body);
        if let Some(state) = state
            && state.series.is_some()
            && let Some(error) = &state.error
        {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger_foreground)
                    .child(format!("刷新失败：{error}")),
            );
        }
        card
    }

    /// 行情工作区：左侧 K 线大图，右侧盘口。
    fn market_workspace(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .w_full()
            .h(px(560.))
            .gap_3()
            .child(self.kline_chart(window, cx))
            .child(self.order_book_panel(cx))
    }

    /// 渲染 20 档盘口卡片：卖盘在上、最新价居中、买盘在下。
    fn order_book_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let live_color = if self.order_book_error.is_some() {
            cx.theme().danger_foreground
        } else {
            cx.theme().chart_bullish
        };
        let mut card = v_flex()
            .w(px(300.))
            .h_full()
            .gap_2()
            .p_2()
            .border_1()
            .rounded_md()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted.opacity(0.65))
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .px_1()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(live_color))
                            .child(div().text_sm().child("盘口")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("买/卖 {ORDER_BOOK_VISIBLE_LEVELS} 档")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .px_1()
                    .pb_1()
                    .border_b_1()
                    .border_color(cx.theme().border.opacity(0.7))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("价格")
                    .child("数量"),
            );

        let Some(book) = &self.order_book else {
            let (message, color) = match &self.order_book_error {
                Some(error) => (error.clone(), cx.theme().danger_foreground),
                None => ("正在获取盘口...".to_owned(), cx.theme().muted_foreground),
            };
            return card.child(placeholder_text(message, color));
        };

        let ask_color = cx.theme().chart_bearish;
        let bid_color = cx.theme().chart_bullish;
        let muted = cx.theme().muted_foreground;

        let ask_count = book.asks.len().min(ORDER_BOOK_VISIBLE_LEVELS);
        let bid_count = book.bids.len().min(ORDER_BOOK_VISIBLE_LEVELS);
        let ask_depths = cumulative_depths(&book.asks[..ask_count]);
        let bid_depths = cumulative_depths(&book.bids[..bid_count]);
        let max_depth = ask_depths
            .last()
            .copied()
            .unwrap_or_default()
            .max(bid_depths.last().copied().unwrap_or_default());

        let mut asks = v_flex()
            .w_full()
            .p_1()
            .gap(px(1.))
            .rounded_sm()
            .border_1()
            .border_color(ask_color.opacity(0.16))
            .bg(ask_color.opacity(0.06));
        for index in (0..ask_count).rev() {
            let ratio = depth_ratio(ask_depths[index], max_depth);
            asks = asks.child(order_book_row(
                &book.asks[index],
                ask_color,
                muted,
                ask_color,
                ratio,
            ));
        }
        let mut bids = v_flex()
            .w_full()
            .p_1()
            .gap(px(1.))
            .rounded_sm()
            .border_1()
            .border_color(bid_color.opacity(0.16))
            .bg(bid_color.opacity(0.06));
        for index in 0..bid_count {
            let ratio = depth_ratio(bid_depths[index], max_depth);
            bids = bids.child(order_book_row(
                &book.bids[index],
                bid_color,
                muted,
                bid_color,
                ratio,
            ));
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

        card = card.child(asks).child(
            h_flex()
                .h(px(34.))
                .px_2()
                .items_center()
                .justify_between()
                .rounded_sm()
                .border_1()
                .border_color(price_color.opacity(0.2))
                .bg(price_color.opacity(0.09))
                .child(div().text_lg().text_color(price_color).child(price_text))
                .child(div().text_xs().text_color(muted).child(spread)),
        );
        card = card.child(bids);
        if let Some(error) = &self.order_book_error {
            card = card.child(
                div()
                    .px_1()
                    .text_xs()
                    .text_color(cx.theme().danger_foreground)
                    .child(format!("刷新失败：{error}")),
            );
        }
        card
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

fn order_book_row(
    level: &ExchangeOrderBookLevel,
    price_color: Hsla,
    quantity_color: Hsla,
    depth_color: Hsla,
    depth_ratio: f32,
) -> impl IntoElement {
    h_flex()
        .relative()
        .h(px(19.))
        .w_full()
        .px_1()
        .items_center()
        .justify_between()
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
                .bg(depth_color.opacity(0.14)),
        )
        .child(
            div()
                .text_xs()
                .text_color(price_color)
                .child(compact_number(level.price)),
        )
        .child(
            div()
                .text_xs()
                .text_color(quantity_color)
                .child(compact_number(level.quantity)),
        )
}

fn cumulative_depths(levels: &[ExchangeOrderBookLevel]) -> Vec<f32> {
    let mut total = 0.0_f32;
    levels
        .iter()
        .map(|level| {
            total += level.quantity.to_f32().unwrap_or_default().max(0.0);
            total
        })
        .collect()
}

fn depth_ratio(value: f32, max: f32) -> f32 {
    if value <= 0.0 || max <= f32::EPSILON || !max.is_finite() {
        0.0
    } else {
        (value / max).clamp(0.05, 1.0)
    }
}

fn kline_stat(label: &'static str, value: String, cx: &App) -> impl IntoElement {
    h_flex()
        .gap_1()
        .items_center()
        .child(div().text_color(cx.theme().muted_foreground).child(label))
        .child(div().child(value))
}

fn compact_number(value: Decimal) -> String {
    let text = format!("{:.4}", value);
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn placeholder_text(message: String, color: Hsla) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(color)
        .child(message)
        .into_any_element()
}

impl Render for MarketPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.gateway.is_some();
        let has_exchange = self.exchange_gateway.is_some();
        let status = self.status.text();
        let is_error = self.status.is_error();

        let mut root = v_flex().size_full().p_4().gap_3();
        if has_exchange {
            // 实时行情与 K 线依赖服务端代理外部行情源；未登录时也可通过公开
            // 接口默认展示 BTC/USDT 行情图。
            root = root
                .child(self.ticker_bar(cx))
                .child(self.market_workspace(window, cx));
        }
        if self.show_quote_management {
            root = root.child(self.form_bar(cx));
            if connected {
                let border = cx.theme().border;
                root = root.child(paginated_table(
                    &self.table,
                    self.pagination_bar(cx),
                    border,
                ));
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

            root = root.child(
                div()
                    .text_sm()
                    .text_color(if is_error {
                        cx.theme().danger
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(status),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{TickerBanner, cumulative_depths, depth_ratio, ticker_banner};
    use rust_decimal::Decimal;
    use trade_contract::models::market::{ExchangeOrderBookLevel, ExchangeTicker};

    fn sample_ticker() -> ExchangeTicker {
        serde_json::from_str(
            r#"{"exchange":"binance","symbol":"BTC-USDT","price":"44310.99","change_percent":"-2.752","updated_at":"2026-12-18T08:00:00Z"}"#,
        )
        .expect("sample ticker is valid JSON")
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
        assert_eq!(depths, vec![10.0, 40.0]);
        assert_eq!(depth_ratio(10.0, 40.0), 0.25);
        assert_eq!(depth_ratio(0.1, 40.0), 0.05);
        assert_eq!(depth_ratio(0.0, 40.0), 0.0);
        assert_eq!(depth_ratio(10.0, 0.0), 0.0);
    }

    #[test]
    fn maps_ticker_state_to_banner_variants() {
        // 已连接但首次请求尚未返回时显示“正在获取”。
        assert_eq!(ticker_banner(None, None), TickerBanner::Loading);
        // 首次请求失败时展示失败原因，而不是停在加载中。
        assert_eq!(
            ticker_banner(None, Some("网络错误")),
            TickerBanner::Failed("网络错误")
        );

        let ticker = sample_ticker();
        assert_eq!(
            ticker_banner(Some(&ticker), None),
            TickerBanner::Ready {
                ticker: &ticker,
                stale_error: None,
            }
        );
        // 已拿到快照后刷新失败：保留上次价格并附加失败提示。
        assert_eq!(
            ticker_banner(Some(&ticker), Some("行情源暂时不可用，请稍后重试")),
            TickerBanner::Ready {
                ticker: &ticker,
                stale_error: Some("行情源暂时不可用，请稍后重试"),
            }
        );
    }
}
