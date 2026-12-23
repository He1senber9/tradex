//! 交易所公开行情代理子服务。
//!
//! 只负责行情查询参数规范化、实时 WebSocket 缓存回退和延迟探测委托，不感知
//! 账户查询与收益缓存逻辑。

use std::sync::Arc;

use chrono::{DateTime, Utc};

use crate::error::{AppError, ValidationIssue};
use crate::services::validation;
use trade_contract::models::market::{
    ExchangeKlineQuery, ExchangeKlineSeries, ExchangeLatencyList, ExchangeOrderBook,
    ExchangeOrderBookQuery, ExchangeTicker, ExchangeTickerQuery,
};
use trade_domain::models::market::{ExchangeKline, ExchangeMarket, KlineInterval};

use super::{
    ExchangeLatencyProbe, ExchangeMarketSource, ExchangeProxyState, MAX_KLINE_LIMIT,
    MIN_KLINE_LIMIT, market_stream::BinanceSpotStream,
};

/// 交易所公开行情与延迟探测的内部委托服务。
#[derive(Clone)]
pub(super) struct MarketProxyService {
    source: Arc<dyn ExchangeMarketSource>,
    latency: Arc<dyn ExchangeLatencyProbe>,
    proxy_state: Arc<ExchangeProxyState>,
    binance_stream: Option<Arc<BinanceSpotStream>>,
}

impl MarketProxyService {
    /// 使用行情源、延迟探测器和代理状态创建行情代理子服务。
    pub(super) fn new(
        source: Arc<dyn ExchangeMarketSource>,
        latency: Arc<dyn ExchangeLatencyProbe>,
        proxy_state: Arc<ExchangeProxyState>,
    ) -> Self {
        Self {
            source,
            latency,
            proxy_state,
            binance_stream: None,
        }
    }

    /// 替换运行时状态引用的代理配置，供完整构造币安服务时注入共享状态。
    pub(super) fn replace_proxy_state(&mut self, proxy_state: Arc<ExchangeProxyState>) {
        self.proxy_state = proxy_state;
    }

    /// 注入币安现货公开行情流；未注入时全部回退 REST。
    pub(super) fn set_binance_stream(&mut self, stream: Arc<BinanceSpotStream>) {
        self.binance_stream = Some(stream);
    }

    /// 规范化交易代码后查询实时行情。
    ///
    /// # Errors
    ///
    /// 交易代码为空、过长或包含非法字符时返回校验错误；行情源不可达或响应
    /// 无法解析时返回 [`AppError::ExchangeUnavailable`]。
    pub(super) async fn ticker(
        &self,
        query: ExchangeTickerQuery,
    ) -> Result<ExchangeTicker, AppError> {
        let symbol = validation::normalize_symbol(&query.symbol)?;
        if query.exchange == ExchangeMarket::Binance
            && !self.proxy_state.enabled()
            && let Some(stream) = &self.binance_stream
        {
            if let Some(ticker) = stream.ticker(&symbol) {
                return Ok(ticker);
            }
            stream.subscribe_ticker(&symbol);
        }
        self.source.ticker(query.exchange, symbol).await
    }

    /// 规范化查询参数后查询 K 线序列。
    ///
    /// # Errors
    ///
    /// 交易代码非法或 K 线数量超出 `1..=1000` 时返回校验错误；行情源不可达
    /// 或响应无法解析时返回 [`AppError::ExchangeUnavailable`]。
    pub(super) async fn klines(
        &self,
        query: ExchangeKlineQuery,
    ) -> Result<ExchangeKlineSeries, AppError> {
        let symbol = validation::normalize_symbol(&query.symbol)?;
        if !(MIN_KLINE_LIMIT..=MAX_KLINE_LIMIT).contains(&query.limit) {
            return Err(AppError::validation(
                "limit",
                ValidationIssue::KlineLimitOutOfRange {
                    min: MIN_KLINE_LIMIT,
                    max: MAX_KLINE_LIMIT,
                },
            ));
        }
        if query.exchange == ExchangeMarket::Binance
            && !self.proxy_state.enabled()
            && let Some(stream) = &self.binance_stream
        {
            if let Some(items) = stream.klines(&symbol, query.interval, query.limit) {
                return Ok(ExchangeKlineSeries {
                    exchange: query.exchange.as_str().to_owned(),
                    symbol,
                    interval: query.interval,
                    items,
                    updated_at: Utc::now(),
                });
            }
            let items = self
                .source
                .klines(query.exchange, symbol.clone(), query.interval, query.limit)
                .await?;
            stream.subscribe_kline(&symbol, query.interval);
            stream.seed_klines(&symbol, query.interval, &items);
            return Ok(ExchangeKlineSeries {
                exchange: query.exchange.as_str().to_owned(),
                symbol,
                interval: query.interval,
                items,
                updated_at: Utc::now(),
            });
        }
        let items = self
            .source
            .klines(query.exchange, symbol.clone(), query.interval, query.limit)
            .await?;
        Ok(ExchangeKlineSeries {
            exchange: query.exchange.as_str().to_owned(),
            symbol,
            interval: query.interval,
            items,
            updated_at: Utc::now(),
        })
    }

    /// 并发探测各交易所公开接口的网络延迟。
    pub(super) async fn exchange_latencies(&self) -> ExchangeLatencyList {
        self.latency.probe().await
    }

    /// 分页拉取历史 K 线，用于回测。
    ///
    /// # Errors
    ///
    /// 交易代码非法、时间范围无效或行情源不可达时返回错误。
    pub(super) async fn historical_klines(
        &self,
        symbol: &str,
        interval: KlineInterval,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<ExchangeKline>, AppError> {
        let symbol = validation::normalize_symbol(symbol)?;
        if start >= end {
            return Err(AppError::validation(
                "start_time",
                ValidationIssue::BacktestTimeRangeInvalid,
            ));
        }
        self.source
            .historical_klines(symbol, interval, start, end)
            .await
    }

    /// 规范化查询参数后查询盘口快照。
    ///
    /// # Errors
    ///
    /// 交易代码非法或档位不在支持列表时返回校验错误；行情源不可达或响应
    /// 无法解析时返回 [`AppError::ExchangeUnavailable`]。
    pub(super) async fn order_book(
        &self,
        query: ExchangeOrderBookQuery,
    ) -> Result<ExchangeOrderBook, AppError> {
        let symbol = validation::normalize_symbol(&query.symbol)?;
        if !matches!(query.limit, 5 | 10 | 20 | 50 | 100 | 500 | 1000 | 5000) {
            return Err(AppError::validation(
                "limit",
                ValidationIssue::OrderBookLimitInvalid,
            ));
        }
        if query.exchange == ExchangeMarket::Binance
            && !self.proxy_state.enabled()
            && let Some(stream) = &self.binance_stream
        {
            if let Some(book) = stream.depth(&symbol, query.limit) {
                return Ok(book);
            }
            stream.subscribe_depth(&symbol);
        }
        self.source.depth(query.exchange, symbol, query.limit).await
    }
}
