//! 外部交易所行情与账户代理服务门面。
//!
//! 客户端不直接访问交易所：所有外部请求都经服务端发起，便于统一处理超时、
//! 鉴权和错误映射。`ExchangeService` 只作为稳定门面，将公开行情、私有账户
//! 与收益缓存、代理配置分别委托给内部子服务；具体交易所数据源实现位于
//! [`binance`]、[`okx_market`]、`binance_account` 等子模块。

mod account_proxy;
mod binance;
mod binance_account;
mod latency;
mod market_proxy;
mod market_stream;
mod okx_account;
mod okx_market;
mod profit_history;
mod proxy;

use std::{sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;

use crate::{
    error::AppError,
    repository::{
        exchange_proxy_repository::ExchangeProxyRepository,
        profit_history_repository::{ProfitHistoryStore, SERVICE_OWNER_KEY},
    },
};
use trade_contract::models::{
    binance::{BinanceAccountPositionsRequest, BinancePositionList},
    exchange_account::{
        ExchangeAccountOverview, ExchangeAccountOverviewRequest, ExchangeEgressIp,
        ExchangeProfitHistory, ExchangeProfitHistoryRequest, ExchangeProxySetting,
        UpdateExchangeProxySettingRequest,
    },
    market::{
        ExchangeKlineQuery, ExchangeKlineSeries, ExchangeLatencyList, ExchangeOrderBook,
        ExchangeOrderBookQuery, ExchangeTicker, ExchangeTickerQuery,
    },
};
use trade_domain::models::{
    binance::BinancePosition,
    exchange_account::{
        ExchangeAccountKind, ExchangeAccountProvider, ExchangeProfitDailyPoint, ExchangeProfitEvent,
    },
    market::{ExchangeKline, ExchangeMarket, KlineInterval},
};

use account_proxy::AccountProxyService;
use binance::BinanceMarketSource;
use binance_account::BinanceAccountSource;
use latency::EmptyExchangeLatencyProbe;
pub use latency::{ExchangeLatencyProbe, HttpExchangeLatencyProbe};
use market_proxy::MarketProxyService;
use market_stream::BinanceSpotStream;
use okx_market::OkxMarketSource;
use proxy::ExchangeHttpClient;
pub(crate) use proxy::{DEFAULT_EXCHANGE_PROXY_URL, ExchangeProxyService, ExchangeProxyState};

/// 计入 OpenAPI 响应的交易所标识。
pub(super) const BINANCE_EXCHANGE: &str = "binance";
/// OKX 交易所标识。
pub(super) const OKX_EXCHANGE: &str = "okx";
/// 单次外部行情请求的超时时间，避免行情源不可达时长时间占用请求任务。
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(5);
/// 单次 K 线查询允许的最小数量。
pub(super) const MIN_KLINE_LIMIT: u32 = 1;
/// 单次 K 线查询允许的最大数量（与币安单次上限一致）。
pub(super) const MAX_KLINE_LIMIT: u32 = 1000;
/// 币安 API Key/Secret 允许的最大字符数。
pub(super) const MAX_BINANCE_CREDENTIAL_LEN: usize = 128;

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
    market: MarketProxyService,
    account: AccountProxyService,
    proxy: ExchangeProxyService,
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
        let proxy_state = Arc::new(ExchangeProxyState::new(
            false,
            DEFAULT_EXCHANGE_PROXY_URL.to_owned(),
        ));
        Self {
            market: MarketProxyService::new(source, latency, proxy_state.clone()),
            account: AccountProxyService::new(account, Arc::new(NoopProfitHistoryStore)),
            proxy: ExchangeProxyService::new(Arc::new(NoopExchangeProxyRepository), proxy_state),
        }
    }

    /// 注入币安现货公开行情流；未注入时全部回退 REST。
    fn with_binance_stream(mut self, stream: Arc<BinanceSpotStream>) -> Self {
        self.market.set_binance_stream(stream);
        self
    }

    /// 注入按账户维度的收益打点缓存。
    pub(crate) fn with_profit_store(mut self, store: Arc<dyn ProfitHistoryStore>) -> Self {
        self.account.set_profit_store(store);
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
        service.market.replace_proxy_state(options.proxy.clone());
        service.proxy = ExchangeProxyService::new(options.proxy_repository, options.proxy);
        Ok(service)
    }

    /// 读取当前交易所请求代理配置。
    ///
    /// # Errors
    ///
    /// 读取持久化配置失败时返回内部错误。
    pub async fn exchange_proxy_setting(&self) -> Result<ExchangeProxySetting, AppError> {
        self.proxy.exchange_proxy_setting().await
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
        self.proxy.update_exchange_proxy_setting(request).await
    }

    /// 规范化交易代码后查询实时行情。
    ///
    /// # Errors
    ///
    /// 交易代码为空、过长或包含非法字符时返回校验错误；行情源不可达或响应
    /// 无法解析时返回 [`AppError::ExchangeUnavailable`]。
    pub async fn ticker(&self, query: ExchangeTickerQuery) -> Result<ExchangeTicker, AppError> {
        self.market.ticker(query).await
    }

    /// 规范化查询参数后查询 K 线序列。
    ///
    /// # Errors
    ///
    /// 交易代码非法或 K 线数量超出 `1..=1000` 时返回校验错误；行情源不可达
    /// 或响应无法解析时返回 [`AppError::ExchangeUnavailable`]。
    pub async fn klines(&self, query: ExchangeKlineQuery) -> Result<ExchangeKlineSeries, AppError> {
        self.market.klines(query).await
    }

    /// 并发探测各交易所公开接口的网络延迟。
    pub async fn exchange_latencies(&self) -> ExchangeLatencyList {
        self.market.exchange_latencies().await
    }

    /// 使用调用方提供的 API 凭证查询币安合约账户当前仓位。
    ///
    /// 凭证仅用于本次上游签名请求，不落库、不写日志。
    ///
    /// # Errors
    ///
    /// API Key/Secret 为空或过长时返回校验错误；凭证无效或无权限时返回
    /// [`crate::error::ValidationIssue::BinanceCredentialsInvalid`] 校验错误；上游不可达时
    /// 返回 [`AppError::ExchangeUnavailable`]。
    pub async fn binance_positions(
        &self,
        request: BinanceAccountPositionsRequest,
    ) -> Result<BinancePositionList, AppError> {
        self.account.binance_positions(request).await
    }

    /// 查询交易所子账户手续费率与账户收益概览。
    ///
    /// 凭证仅用于本次上游签名请求，不落库、不写日志。
    ///
    /// # Errors
    ///
    /// API Key/Secret/Passphrase 为空或过长时返回校验错误；凭证无效或缺少权限时
    /// 返回 [`crate::error::ValidationIssue::ExchangeCredentialsInvalid`]；上游不可达时返回
    /// [`AppError::ExchangeUnavailable`]。
    pub async fn account_overview(
        &self,
        request: ExchangeAccountOverviewRequest,
    ) -> Result<ExchangeAccountOverview, AppError> {
        self.account.account_overview(request).await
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
        self.market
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
        self.account.profit_history(request, owner).await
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
        self.market.order_book(query).await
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
