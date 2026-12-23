//! 外部交易所行情的只读代理服务。
//!
//! 客户端不直接访问交易所：所有外部请求都经服务端发起，便于统一处理超时、
//! 鉴权和错误映射。具体交易所数据源实现位于 [`binance`] 子模块，本模块只
//! 负责用例编排与参数校验。

mod binance;
mod binance_account;
mod latency;
mod market_stream;
mod okx_account;
mod okx_market;
mod profit_history;
mod proxy;

use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::Arc,
    time::Duration,
};

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;

use crate::{
    error::{AppError, ValidationIssue},
    models::{
        binance::{BinanceAccountPositionsRequest, BinancePosition, BinancePositionList},
        exchange_account::{
            ExchangeAccountKind, ExchangeAccountOverview, ExchangeAccountOverviewRequest,
            ExchangeAccountProvider, ExchangeEgressIp, ExchangeProfitDailyPoint,
            ExchangeProfitEvent, ExchangeProfitHistory, ExchangeProfitHistoryRequest,
            ExchangeProfitRange, ExchangeProxySetting, UpdateExchangeProxySettingRequest,
        },
        market::{
            ExchangeKline, ExchangeKlineQuery, ExchangeKlineSeries, ExchangeLatencyList,
            ExchangeMarket, ExchangeOrderBook, ExchangeOrderBookQuery, ExchangeTicker,
            ExchangeTickerQuery, KlineInterval,
        },
    },
    repository::{
        exchange_proxy_repository::ExchangeProxyRepository,
        profit_history_repository::{ProfitHistoryStore, SERVICE_OWNER_KEY},
    },
};

use latency::EmptyExchangeLatencyProbe;

use binance::BinanceMarketSource;
use binance_account::BinanceAccountSource;
pub use latency::{ExchangeLatencyProbe, HttpExchangeLatencyProbe};
use market_stream::BinanceSpotStream;
use okx_market::OkxMarketSource;
pub(crate) use proxy::{DEFAULT_EXCHANGE_PROXY_URL, ExchangeProxyState};
use proxy::{ExchangeHttpClient, validate_proxy_url};

/// 计入 OpenAPI 响应的交易所标识。
pub(super) const BINANCE_EXCHANGE: &str = "binance";
/// OKX 交易所标识。
pub(super) const OKX_EXCHANGE: &str = "okx";
/// 单次外部行情请求的超时时间，避免行情源不可达时长时间占用请求任务。
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(5);
/// 单次 K 线查询允许的最小数量。
const MIN_KLINE_LIMIT: u32 = 1;
/// 单次 K 线查询允许的最大数量（与币安单次上限一致）。
const MAX_KLINE_LIMIT: u32 = 1000;
/// 币安 API Key/Secret 允许的最大字符数。
const MAX_BINANCE_CREDENTIAL_LEN: usize = 128;

const PROFIT_HISTORY_SYNC_TTL_SECONDS: i64 = 300;
/// 收益同步锁的分片数量，用固定分片替代按账户无限增长的锁表。
const PROFIT_SYNC_LOCK_SHARDS: usize = 64;

/// 收益历史缓存的调用主体，用于隔离不同主体的缓存数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfitHistoryOwner {
    /// 共享 API Token（服务间调用）。
    Service,
    /// 登录用户会话。
    User(uuid::Uuid),
}

impl ProfitHistoryOwner {
    /// 生成写入数据库与锁表的归属键。
    pub(crate) fn cache_key(self) -> String {
        match self {
            Self::Service => SERVICE_OWNER_KEY.to_owned(),
            Self::User(user_id) => format!("user:{user_id}"),
        }
    }
}

fn floor_day_utc(time: DateTime<Utc>) -> DateTime<Utc> {
    let timestamp = time.timestamp();
    let floored = timestamp - timestamp.rem_euclid(86_400);
    DateTime::from_timestamp(floored, 0).unwrap_or(time)
}

fn events_to_tuples(
    events: Vec<ExchangeProfitEvent>,
) -> Vec<(DateTime<Utc>, rust_decimal::Decimal)> {
    events
        .into_iter()
        .map(|event| (event.timestamp, event.amount))
        .collect()
}

/// 交易所行情数据源抽象，便于测试注入固定响应。
pub trait ExchangeMarketSource: Send + Sync {
    /// 查询单个交易对的实时行情快照，`symbol` 已规范化为大写交易代码。
    fn ticker(
        &self,
        exchange: ExchangeMarket,
        symbol: String,
    ) -> BoxFuture<'_, Result<ExchangeTicker, AppError>>;

    /// 查询单个交易对的 K 线序列，`symbol` 已规范化为大写交易代码。
    fn klines(
        &self,
        exchange: ExchangeMarket,
        symbol: String,
        interval: KlineInterval,
        limit: u32,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, AppError>>;

    /// 查询单个交易对的盘口快照，`symbol` 已规范化为大写交易代码。
    fn depth(
        &self,
        exchange: ExchangeMarket,
        symbol: String,
        limit: u32,
    ) -> BoxFuture<'_, Result<ExchangeOrderBook, AppError>>;

    /// 分页拉取历史 K 线（默认仅币安现货数据源支持）。
    fn historical_klines(
        &self,
        _symbol: String,
        _interval: KlineInterval,
        _start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, AppError>> {
        Box::pin(async {
            Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "historical klines source is not configured"
            )))
        })
    }
}

/// 按交易所路由公开行情请求的组合数据源。
struct CompositeMarketSource {
    binance: Arc<dyn ExchangeMarketSource>,
    futures: Arc<dyn ExchangeMarketSource>,
    okx: Arc<dyn ExchangeMarketSource>,
}

impl ExchangeMarketSource for CompositeMarketSource {
    fn ticker(
        &self,
        exchange: ExchangeMarket,
        symbol: String,
    ) -> BoxFuture<'_, Result<ExchangeTicker, AppError>> {
        match exchange {
            ExchangeMarket::Binance => self.binance.ticker(exchange, symbol),
            ExchangeMarket::BinanceFutures => self.futures.ticker(exchange, symbol),
            ExchangeMarket::Okx => self.okx.ticker(exchange, symbol),
        }
    }

    fn klines(
        &self,
        exchange: ExchangeMarket,
        symbol: String,
        interval: KlineInterval,
        limit: u32,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, AppError>> {
        match exchange {
            ExchangeMarket::Binance => self.binance.klines(exchange, symbol, interval, limit),
            ExchangeMarket::BinanceFutures => {
                self.futures.klines(exchange, symbol, interval, limit)
            }
            ExchangeMarket::Okx => self.okx.klines(exchange, symbol, interval, limit),
        }
    }

    fn depth(
        &self,
        exchange: ExchangeMarket,
        symbol: String,
        limit: u32,
    ) -> BoxFuture<'_, Result<ExchangeOrderBook, AppError>> {
        match exchange {
            ExchangeMarket::Binance => self.binance.depth(exchange, symbol, limit),
            ExchangeMarket::BinanceFutures => self.futures.depth(exchange, symbol, limit),
            ExchangeMarket::Okx => self.okx.depth(exchange, symbol, limit),
        }
    }

    fn historical_klines(
        &self,
        symbol: String,
        interval: KlineInterval,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, AppError>> {
        self.binance.historical_klines(symbol, interval, start, end)
    }
}

/// 交易所账户数据源抽象，便于测试注入固定仓位响应。
pub trait ExchangeAccountSource: Send + Sync {
    /// 使用调用方提供的币安 API 凭证查询合约账户当前非零仓位。
    fn binance_positions(
        &self,
        api_key: String,
        api_secret: String,
    ) -> BoxFuture<'_, Result<Vec<BinancePosition>, AppError>>;

    /// 查询交易所子账户手续费率与收益概览。
    fn account_overview(
        &self,
        _request: ExchangeAccountOverviewRequest,
    ) -> BoxFuture<'_, Result<ExchangeAccountOverview, AppError>> {
        Box::pin(async {
            Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "exchange account source is not configured"
            )))
        })
    }

    /// 查询当前访问交易所的出口 IP。
    fn egress_ip(&self) -> BoxFuture<'_, Result<ExchangeEgressIp, AppError>> {
        Box::pin(async {
            Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "exchange account source is not configured"
            )))
        })
    }

    /// 查询交易所子账户收益波动历史。
    fn profit_history(
        &self,
        _request: ExchangeProfitHistoryRequest,
    ) -> BoxFuture<'_, Result<ExchangeProfitHistory, AppError>> {
        Box::pin(async {
            Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "exchange account source is not configured"
            )))
        })
    }

    /// 查询指定时间范围内的逐笔收益事件。
    #[allow(clippy::too_many_arguments)]
    fn profit_events(
        &self,
        _exchange: ExchangeAccountProvider,
        _account_kind: Option<ExchangeAccountKind>,
        _api_key: String,
        _api_secret: String,
        _passphrase: String,
        _start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeProfitEvent>, AppError>> {
        Box::pin(async {
            Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "exchange account source is not configured"
            )))
        })
    }
}

/// 未配置账户数据源时的占位实现。
struct EmptyExchangeAccountSource;

impl ExchangeAccountSource for EmptyExchangeAccountSource {
    fn binance_positions(
        &self,
        _api_key: String,
        _api_secret: String,
    ) -> BoxFuture<'_, Result<Vec<BinancePosition>, AppError>> {
        Box::pin(async {
            Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "exchange account source is not configured"
            )))
        })
    }
}

struct NoopProfitHistoryStore;

impl ProfitHistoryStore for NoopProfitHistoryStore {
    fn load_events(
        &self,
        _owner_key: String,
        _account_id: uuid::Uuid,
        _exchange: String,
        _start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeProfitEvent>, crate::repository::RepositoryError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn save_events(
        &self,
        _owner_key: String,
        _account_id: uuid::Uuid,
        _exchange: String,
        _events: Vec<ExchangeProfitEvent>,
    ) -> BoxFuture<'_, Result<(), crate::repository::RepositoryError>> {
        Box::pin(async { Ok(()) })
    }

    fn load_synced_at(
        &self,
        _owner_key: String,
        _account_id: uuid::Uuid,
        _exchange: String,
    ) -> BoxFuture<'_, Result<Option<DateTime<Utc>>, crate::repository::RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn save_synced_at(
        &self,
        _owner_key: String,
        _account_id: uuid::Uuid,
        _exchange: String,
        _synced_at: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<(), crate::repository::RepositoryError>> {
        Box::pin(async { Ok(()) })
    }

    fn load_daily_points(
        &self,
        _owner_key: String,
        _account_id: uuid::Uuid,
        _exchange: String,
        _start_date: chrono::NaiveDate,
        _end_date: chrono::NaiveDate,
    ) -> BoxFuture<'_, Result<Vec<ExchangeProfitDailyPoint>, crate::repository::RepositoryError>>
    {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn save_daily_points(
        &self,
        _owner_key: String,
        _account_id: uuid::Uuid,
        _exchange: String,
        _points: Vec<ExchangeProfitDailyPoint>,
    ) -> BoxFuture<'_, Result<(), crate::repository::RepositoryError>> {
        Box::pin(async { Ok(()) })
    }
}

/// 创建币安行情服务所需的配置与依赖。
pub(crate) struct BinanceExchangeOptions {
    /// 币安现货公开行情基址。
    pub(crate) base_url: String,
    /// 币安合约公开行情基址。
    pub(crate) futures_base_url: String,
    /// 币安现货私有接口基址。
    pub(crate) account_base_url: String,
    /// 币安现货公开行情 WebSocket 基址。
    pub(crate) stream_url: String,
    /// OKX 接口基址。
    pub(crate) okx_base_url: String,
    /// 运行时代理开关状态。
    pub(crate) proxy: Arc<ExchangeProxyState>,
    /// 代理配置持久化仓储。
    pub(crate) proxy_repository: Arc<dyn ExchangeProxyRepository>,
}

/// 未配置持久化时的代理配置占位仓储。
struct NoopExchangeProxyRepository;

impl ExchangeProxyRepository for NoopExchangeProxyRepository {
    fn load(
        &self,
    ) -> BoxFuture<'_, Result<Option<ExchangeProxySetting>, crate::repository::RepositoryError>>
    {
        Box::pin(async { Ok(None) })
    }

    fn save(
        &self,
        enabled: bool,
        proxy_url: String,
        updated_at: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<ExchangeProxySetting, crate::repository::RepositoryError>> {
        Box::pin(async move {
            Ok(ExchangeProxySetting {
                enabled,
                proxy_url,
                updated_at,
            })
        })
    }
}

#[derive(Clone)]
/// 交易所行情服务。
pub struct ExchangeService {
    source: Arc<dyn ExchangeMarketSource>,
    latency: Arc<dyn ExchangeLatencyProbe>,
    account: Arc<dyn ExchangeAccountSource>,
    profit_store: Arc<dyn ProfitHistoryStore>,
    proxy_store: Arc<dyn ExchangeProxyRepository>,
    proxy_state: Arc<ExchangeProxyState>,
    sync_locks: Arc<[tokio::sync::Mutex<()>]>,
    binance_stream: Option<Arc<BinanceSpotStream>>,
}

impl ExchangeService {
    /// 使用指定数据源创建行情服务，延迟探测默认返回空列表。
    pub fn new(source: Arc<dyn ExchangeMarketSource>) -> Self {
        Self::with_sources(
            source,
            Arc::new(EmptyExchangeLatencyProbe),
            Arc::new(EmptyExchangeAccountSource),
        )
    }

    /// 使用指定行情数据源与延迟探测器创建服务。
    pub fn with_latency(
        source: Arc<dyn ExchangeMarketSource>,
        latency: Arc<dyn ExchangeLatencyProbe>,
    ) -> Self {
        Self::with_sources(source, latency, Arc::new(EmptyExchangeAccountSource))
    }

    /// 使用行情、延迟与账户数据源创建服务。
    pub fn with_sources(
        source: Arc<dyn ExchangeMarketSource>,
        latency: Arc<dyn ExchangeLatencyProbe>,
        account: Arc<dyn ExchangeAccountSource>,
    ) -> Self {
        Self {
            source,
            latency,
            account,
            profit_store: Arc::new(NoopProfitHistoryStore),
            proxy_store: Arc::new(NoopExchangeProxyRepository),
            proxy_state: Arc::new(ExchangeProxyState::new(
                false,
                DEFAULT_EXCHANGE_PROXY_URL.to_owned(),
            )),
            sync_locks: std::iter::repeat_with(|| tokio::sync::Mutex::new(()))
                .take(PROFIT_SYNC_LOCK_SHARDS)
                .collect::<Vec<_>>()
                .into(),
            binance_stream: None,
        }
    }

    /// 注入币安现货公开行情流；未注入时全部回退 REST。
    fn with_binance_stream(mut self, stream: Arc<BinanceSpotStream>) -> Self {
        self.binance_stream = Some(stream);
        self
    }

    /// 按归属主体、账户和交易所映射到固定分片锁，避免锁表随请求无限增长。
    fn account_sync_lock(
        &self,
        owner_key: &str,
        account_id: uuid::Uuid,
        exchange: &str,
    ) -> &tokio::sync::Mutex<()> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        owner_key.hash(&mut hasher);
        account_id.hash(&mut hasher);
        exchange.hash(&mut hasher);
        let index = hasher.finish() as usize % self.sync_locks.len();
        &self.sync_locks[index]
    }

    /// 注入按账户维度的收益打点缓存。
    pub(crate) fn with_profit_store(mut self, store: Arc<dyn ProfitHistoryStore>) -> Self {
        self.profit_store = store;
        self
    }

    /// 创建以币安公开行情接口为数据源的服务。
    ///
    /// `base_url` 允许部署方在代理或镜像域名之间切换（币安主域名在部分网络
    /// 不可达，默认使用 `data-api.binance.vision`）。
    ///
    /// # Errors
    ///
    /// HTTP 客户端无法构造时返回错误。
    pub(crate) fn binance(options: BinanceExchangeOptions) -> anyhow::Result<Self> {
        let client = ExchangeHttpClient::new(EXCHANGE_TIMEOUT, options.proxy.clone())?;
        let latency_client =
            ExchangeHttpClient::new(Duration::from_secs(3), options.proxy.clone())?;
        let account_client =
            ExchangeHttpClient::new(Duration::from_secs(8), options.proxy.clone())?;
        let okx_base_url = options.okx_base_url.trim().trim_end_matches('/').to_owned();
        let futures_base_url_trimmed = options
            .futures_base_url
            .trim()
            .trim_end_matches('/')
            .to_owned();
        let account_base_url_trimmed = options
            .account_base_url
            .trim()
            .trim_end_matches('/')
            .to_owned();
        let market_source: Arc<dyn ExchangeMarketSource> = Arc::new(CompositeMarketSource {
            binance: Arc::new(BinanceMarketSource::new(
                options.base_url.trim().trim_end_matches('/').to_owned(),
                client.clone(),
            )),
            futures: Arc::new(BinanceMarketSource::futures(
                futures_base_url_trimmed.clone(),
                client.clone(),
            )),
            okx: Arc::new(OkxMarketSource::new(okx_base_url.clone(), client)),
        });
        let mut service = Self::with_sources(
            market_source,
            Arc::new(HttpExchangeLatencyProbe::new(latency_client)),
            Arc::new(BinanceAccountSource::new(
                futures_base_url_trimmed,
                account_base_url_trimmed,
                okx_base_url,
                account_client,
            )),
        )
        .with_binance_stream(Arc::new(BinanceSpotStream::spawn(
            &options.stream_url,
            options.proxy.clone(),
        )));
        service.proxy_state = options.proxy;
        service.proxy_store = options.proxy_repository;
        Ok(service)
    }

    /// 读取当前交易所请求代理配置。
    ///
    /// # Errors
    ///
    /// 读取持久化配置失败时返回内部错误。
    pub async fn exchange_proxy_setting(&self) -> Result<ExchangeProxySetting, AppError> {
        if let Some(stored) = self.proxy_store.load().await.map_err(AppError::internal)? {
            self.proxy_state
                .set(stored.enabled, stored.proxy_url.clone());
            return Ok(stored);
        }
        Ok(ExchangeProxySetting {
            enabled: self.proxy_state.enabled(),
            proxy_url: self.proxy_state.url(),
            updated_at: Utc::now(),
        })
    }

    /// 更新交易所请求代理配置并立即生效。
    ///
    /// # Errors
    ///
    /// 代理地址非法时返回字段校验错误；持久化失败时返回内部错误。
    pub async fn update_exchange_proxy_setting(
        &self,
        request: UpdateExchangeProxySettingRequest,
    ) -> Result<ExchangeProxySetting, AppError> {
        let proxy_url = validate_proxy_url(&request.proxy_url)?;
        let saved = self
            .proxy_store
            .save(request.enabled, proxy_url, Utc::now())
            .await
            .map_err(AppError::internal)?;
        self.proxy_state.set(saved.enabled, saved.proxy_url.clone());
        Ok(saved)
    }

    /// 规范化交易代码后查询实时行情。
    ///
    /// # Errors
    ///
    /// 交易代码为空、过长或包含非法字符时返回校验错误；行情源不可达或响应
    /// 无法解析时返回 [`AppError::ExchangeUnavailable`]。
    pub async fn ticker(&self, query: ExchangeTickerQuery) -> Result<ExchangeTicker, AppError> {
        let symbol = super::validation::normalize_symbol(&query.symbol)?;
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
    pub async fn klines(&self, query: ExchangeKlineQuery) -> Result<ExchangeKlineSeries, AppError> {
        let symbol = super::validation::normalize_symbol(&query.symbol)?;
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
    pub async fn exchange_latencies(&self) -> ExchangeLatencyList {
        self.latency.probe().await
    }

    /// 使用调用方提供的 API 凭证查询币安合约账户当前仓位。
    ///
    /// 凭证仅用于本次上游签名请求，不落库、不写日志。
    ///
    /// # Errors
    ///
    /// API Key/Secret 为空或过长时返回校验错误；凭证无效或无权限时返回
    /// [`ValidationIssue::BinanceCredentialsInvalid`] 校验错误；上游不可达时
    /// 返回 [`AppError::ExchangeUnavailable`]。
    pub async fn binance_positions(
        &self,
        request: BinanceAccountPositionsRequest,
    ) -> Result<BinancePositionList, AppError> {
        let api_key = request.api_key.trim().to_owned();
        if api_key.is_empty() || api_key.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_key",
                ValidationIssue::BinanceApiKeyInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let api_secret = request.api_secret.trim().to_owned();
        if api_secret.is_empty() || api_secret.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_secret",
                ValidationIssue::BinanceApiSecretInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }

        let positions = self.account.binance_positions(api_key, api_secret).await?;
        let total_notional = positions.iter().map(|position| position.notional).sum();
        let total_unrealized_pnl = positions
            .iter()
            .map(|position| position.unrealized_pnl)
            .sum();
        Ok(BinancePositionList {
            exchange: BINANCE_EXCHANGE.to_owned(),
            positions,
            total_notional,
            total_unrealized_pnl,
            updated_at: Utc::now(),
        })
    }

    /// 查询交易所子账户手续费率与账户收益概览。
    ///
    /// 凭证仅用于本次上游签名请求，不落库、不写日志。
    ///
    /// # Errors
    ///
    /// API Key/Secret/Passphrase 为空或过长时返回校验错误；凭证无效或缺少权限时
    /// 返回 [`ValidationIssue::ExchangeCredentialsInvalid`]；上游不可达时返回
    /// [`AppError::ExchangeUnavailable`]。
    pub async fn account_overview(
        &self,
        request: ExchangeAccountOverviewRequest,
    ) -> Result<ExchangeAccountOverview, AppError> {
        let api_key = request.api_key.trim().to_owned();
        if api_key.is_empty() || api_key.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_key",
                ValidationIssue::ExchangeApiKeyInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let api_secret = request.api_secret.trim().to_owned();
        if api_secret.is_empty() || api_secret.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_secret",
                ValidationIssue::ExchangeApiSecretInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let passphrase = request.passphrase.trim().to_owned();
        if request.exchange == ExchangeAccountProvider::Okx
            && (passphrase.is_empty() || passphrase.len() > MAX_BINANCE_CREDENTIAL_LEN)
        {
            return Err(AppError::validation(
                "passphrase",
                ValidationIssue::ExchangePassphraseInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        self.account
            .account_overview(ExchangeAccountOverviewRequest {
                exchange: request.exchange,
                account_kind: request.account_kind,
                api_key,
                api_secret,
                passphrase,
            })
            .await
    }

    /// 分页拉取历史 K 线，用于回测。
    ///
    /// # Errors
    ///
    /// 交易代码非法、时间范围无效或行情源不可达时返回错误。
    pub async fn historical_klines(
        &self,
        symbol: &str,
        interval: KlineInterval,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<ExchangeKline>, AppError> {
        let symbol = super::validation::normalize_symbol(symbol)?;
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

    /// 查询当前访问交易所使用的出口 IP。
    ///
    /// # Errors
    ///
    /// 出口 IP 探测服务不可达或响应异常时返回 [`AppError::ExchangeUnavailable`]。
    pub async fn egress_ip(&self) -> Result<ExchangeEgressIp, AppError> {
        self.account.egress_ip().await
    }

    /// 查询交易所子账户收益波动历史。
    ///
    /// 凭证仅用于本次上游签名请求，不落库、不写日志。收益缓存按 `owner`
    /// 隔离，不同调用主体即使传入相同 `account_id` 也不会互相读写缓存。
    ///
    /// # Errors
    ///
    /// API Key/Secret/Passphrase 为空或过长时返回校验错误；交易所拒绝请求、
    /// 上游不可达或响应异常时返回相应错误。
    pub async fn profit_history(
        &self,
        request: ExchangeProfitHistoryRequest,
        owner: ProfitHistoryOwner,
    ) -> Result<ExchangeProfitHistory, AppError> {
        let api_key = request.api_key.trim().to_owned();
        if api_key.is_empty() || api_key.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_key",
                ValidationIssue::ExchangeApiKeyInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let api_secret = request.api_secret.trim().to_owned();
        if api_secret.is_empty() || api_secret.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_secret",
                ValidationIssue::ExchangeApiSecretInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let passphrase = request.passphrase.trim().to_owned();
        if request.exchange == ExchangeAccountProvider::Okx
            && (passphrase.is_empty() || passphrase.len() > MAX_BINANCE_CREDENTIAL_LEN)
        {
            return Err(AppError::validation(
                "passphrase",
                ValidationIssue::ExchangePassphraseInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let exchange_key = request.exchange.as_str().to_owned();
        let owner_key = owner.cache_key();
        let range = request.range;
        let account_kind = request.account_kind;
        let now = Utc::now();

        if let Some(account_id) = request.account_id {
            // 同一归属主体与账户的收益同步串行化，避免并发点击多个时间范围重复拉取交易所数据。
            let sync_lock = self.account_sync_lock(&owner_key, account_id, &exchange_key);
            let _sync_guard = sync_lock.lock().await;
            let buckets = profit_history::profit_buckets(range, now);
            let needed_start = buckets[0].0;
            let needed_end = buckets.last().map_or(now, |(_, end)| *end);
            let synced_at = match self
                .profit_store
                .load_synced_at(owner_key.clone(), account_id, exchange_key.clone())
                .await
            {
                Ok(synced_at) => synced_at,
                Err(error) => {
                    tracing::warn!(error = %error, "failed to load profit sync time");
                    None
                }
            };

            let cached_daily = if range != ExchangeProfitRange::Day {
                match self
                    .profit_store
                    .load_daily_points(
                        owner_key.clone(),
                        account_id,
                        exchange_key.clone(),
                        needed_start.date_naive(),
                        needed_end.date_naive(),
                    )
                    .await
                {
                    Ok(points) => points,
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to load cached daily profit points");
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            };
            if range != ExchangeProfitRange::Day
                && (synced_at.is_some() || !cached_daily.is_empty())
            {
                let daily_tuples: Vec<_> = cached_daily
                    .iter()
                    .map(|point| (point.date, point.profit))
                    .collect();
                return Ok(profit_history::build_profit_history_from_daily(
                    &exchange_key,
                    range,
                    &buckets,
                    &daily_tuples,
                ));
            }

            let cached_events = if range == ExchangeProfitRange::Day {
                match self
                    .profit_store
                    .load_events(
                        owner_key.clone(),
                        account_id,
                        exchange_key.clone(),
                        needed_start,
                        now,
                    )
                    .await
                {
                    Ok(events) => events,
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to load cached profit events");
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            };
            if range == ExchangeProfitRange::Day
                && synced_at.is_some_and(|time| {
                    now.signed_duration_since(time).num_seconds() < PROFIT_HISTORY_SYNC_TTL_SECONDS
                })
            {
                return Ok(profit_history::build_profit_history(
                    &exchange_key,
                    range,
                    &buckets,
                    events_to_tuples(cached_events),
                ));
            }

            let year_start = profit_history::profit_buckets(ExchangeProfitRange::Year, now)[0].0;
            let fetch_start =
                synced_at.map_or(year_start, |time| floor_day_utc(time).max(year_start));
            return match self
                .account
                .profit_events(
                    request.exchange,
                    account_kind,
                    api_key,
                    api_secret,
                    passphrase,
                    fetch_start,
                    now,
                )
                .await
            {
                Ok(new_events) => {
                    let mut daily_map: BTreeMap<chrono::NaiveDate, rust_decimal::Decimal> =
                        BTreeMap::new();
                    for event in &new_events {
                        *daily_map
                            .entry(event.timestamp.date_naive())
                            .or_insert(rust_decimal::Decimal::ZERO) += event.amount;
                    }
                    let daily_points: Vec<ExchangeProfitDailyPoint> = daily_map
                        .into_iter()
                        .map(|(date, profit)| ExchangeProfitDailyPoint { date, profit })
                        .collect();
                    let recent_cutoff = now - chrono::Duration::days(7);
                    let recent_events: Vec<ExchangeProfitEvent> = new_events
                        .into_iter()
                        .filter(|event| event.timestamp >= recent_cutoff)
                        .collect();
                    if let Err(error) = self
                        .profit_store
                        .save_events(
                            owner_key.clone(),
                            account_id,
                            exchange_key.clone(),
                            recent_events.clone(),
                        )
                        .await
                    {
                        tracing::warn!(error = %error, "failed to persist recent profit events");
                    }
                    if let Err(error) = self
                        .profit_store
                        .save_daily_points(
                            owner_key.clone(),
                            account_id,
                            exchange_key.clone(),
                            daily_points.clone(),
                        )
                        .await
                    {
                        tracing::warn!(error = %error, "failed to persist daily profit points");
                    }
                    if let Err(error) = self
                        .profit_store
                        .save_synced_at(owner_key.clone(), account_id, exchange_key.clone(), now)
                        .await
                    {
                        tracing::warn!(error = %error, "failed to persist profit sync time");
                    }

                    if range == ExchangeProfitRange::Day {
                        let merged = self
                            .profit_store
                            .load_events(
                                owner_key.clone(),
                                account_id,
                                exchange_key.clone(),
                                needed_start,
                                now,
                            )
                            .await
                            .unwrap_or(recent_events);
                        Ok(profit_history::build_profit_history(
                            &exchange_key,
                            range,
                            &buckets,
                            events_to_tuples(merged),
                        ))
                    } else {
                        let daily = self
                            .profit_store
                            .load_daily_points(
                                owner_key.clone(),
                                account_id,
                                exchange_key.clone(),
                                needed_start.date_naive(),
                                needed_end.date_naive(),
                            )
                            .await
                            .unwrap_or(daily_points);
                        let daily_tuples: Vec<_> = daily
                            .iter()
                            .map(|point| (point.date, point.profit))
                            .collect();
                        Ok(profit_history::build_profit_history_from_daily(
                            &exchange_key,
                            range,
                            &buckets,
                            &daily_tuples,
                        ))
                    }
                }
                Err(error) => {
                    if range == ExchangeProfitRange::Day
                        && (synced_at.is_some() || !cached_events.is_empty())
                    {
                        tracing::warn!(
                            error = %error,
                            "exchange profit events failed, using cached intraday events"
                        );
                        Ok(profit_history::build_profit_history(
                            &exchange_key,
                            range,
                            &buckets,
                            events_to_tuples(cached_events),
                        ))
                    } else if range != ExchangeProfitRange::Day
                        && (synced_at.is_some() || !cached_daily.is_empty())
                    {
                        tracing::warn!(
                            error = %error,
                            "exchange profit events failed, using cached daily points"
                        );
                        let daily_tuples: Vec<_> = cached_daily
                            .iter()
                            .map(|point| (point.date, point.profit))
                            .collect();
                        Ok(profit_history::build_profit_history_from_daily(
                            &exchange_key,
                            range,
                            &buckets,
                            &daily_tuples,
                        ))
                    } else {
                        Err(error)
                    }
                }
            };
        }

        let fetch_request = ExchangeProfitHistoryRequest {
            account_id: None,
            exchange: request.exchange,
            account_kind,
            api_key,
            api_secret,
            passphrase,
            range,
        };
        self.account.profit_history(fetch_request).await
    }

    /// 规范化查询参数后查询盘口快照。
    ///
    /// # Errors
    ///
    /// 交易代码非法或档位不在支持列表时返回校验错误；行情源不可达或响应
    /// 无法解析时返回 [`crate::error::AppError::ExchangeUnavailable`]。
    pub async fn order_book(
        &self,
        query: ExchangeOrderBookQuery,
    ) -> Result<ExchangeOrderBook, crate::error::AppError> {
        let symbol = super::validation::normalize_symbol(&query.symbol)?;
        if !matches!(query.limit, 5 | 10 | 20 | 50 | 100 | 500 | 1000 | 5000) {
            return Err(crate::error::AppError::validation(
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

#[cfg(test)]
mod tests {
    use super::ProfitHistoryOwner;

    #[test]
    fn owner_cache_keys_are_distinct_per_principal() {
        let user_id = uuid::Uuid::from_u128(7);

        assert_eq!(ProfitHistoryOwner::Service.cache_key(), "service");
        assert_eq!(
            ProfitHistoryOwner::User(user_id).cache_key(),
            format!("user:{user_id}")
        );
        assert_ne!(
            ProfitHistoryOwner::Service.cache_key(),
            ProfitHistoryOwner::User(user_id).cache_key()
        );
    }
}
