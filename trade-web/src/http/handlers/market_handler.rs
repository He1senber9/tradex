//! HTTP 层行情报价资源的 Axum handler。

use axum::{
    Json,
    extract::{
        Extension, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
};
use uuid::Uuid;

use crate::{
    error::{AppError, ValidationIssue},
    http::{
        auth::AuthPrincipal,
        error::{HttpError, from_json_rejection, from_query_rejection},
        error_responses::{
            AuthFailed, ExchangeUnavailable, InternalFailure, InvalidMarketQuoteId,
            InvalidQueryParams, InvalidRequestBody, MarketQuoteNotFound, SymbolExists,
        },
    },
    i18n::Locale,
    models::{
        binance::{BinanceAccountPositionsRequest, BinancePositionList},
        exchange_account::{
            ExchangeAccountOverview, ExchangeAccountOverviewRequest, ExchangeEgressIp,
            ExchangeProfitHistory, ExchangeProfitHistoryRequest, ExchangeProxySetting,
            UpdateExchangeProxySettingRequest,
        },
        market::{
            CreateMarketQuoteRequest, ExchangeKlineQuery, ExchangeKlineSeries, ExchangeLatencyList,
            ExchangeOrderBook, ExchangeOrderBookQuery, ExchangeTicker, ExchangeTickerQuery,
            ListMarketQuotesQuery, MarketQuotePage, MarketQuoteResponse, UpdateMarketQuoteRequest,
        },
    },
    services::ProfitHistoryOwner,
    state::AppState,
};

/// 处理 `GET /api/v1/market/quotes`。
///
/// # Errors
///
/// 当查询参数无法反序列化、分页范围非法或仓储查询失败时返回 HTTP 错误。
#[utoipa::path(
    get,
    path = "/market/quotes",
    operation_id = "list_market_quotes",
    tag = "market",
    security(("bearer_auth" = [])),
    params(ListMarketQuotesQuery),
    responses(
        (status = 200, description = "行情报价分页列表", body = MarketQuotePage),
        AuthFailed,
        InvalidQueryParams,
        InternalFailure
    )
)]
pub(crate) async fn list_market_quotes(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ListMarketQuotesQuery>, QueryRejection>,
) -> Result<Json<MarketQuotePage>, HttpError> {
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    state
        .market_service
        .list(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/market/quotes`。
///
/// # Errors
///
/// 当 JSON 请求体格式错误、字段校验失败、交易代码冲突或数据库操作失败时返回
/// HTTP 错误。
#[utoipa::path(
    post,
    path = "/market/quotes",
    operation_id = "create_market_quote",
    tag = "market",
    security(("bearer_auth" = [])),
    request_body = CreateMarketQuoteRequest,
    responses(
        (status = 201, description = "行情报价创建成功", body = MarketQuoteResponse),
        AuthFailed,
        SymbolExists,
        InvalidRequestBody,
        InternalFailure
    )
)]
pub(crate) async fn create_market_quote(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Extension(principal): Extension<AuthPrincipal>,
    payload: Result<Json<CreateMarketQuoteRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<MarketQuoteResponse>), HttpError> {
    principal
        .require_service()
        .map_err(|error| HttpError::new(error, locale))?;
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    let quote = state
        .market_service
        .create(request)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok((StatusCode::CREATED, Json(quote)))
}

/// 处理 `GET /api/v1/market/quotes/{id}`。
///
/// # Errors
///
/// ID 不是合法 UUID 时返回 `422`；行情报价不存在时返回 `404`。
#[utoipa::path(
    get,
    path = "/market/quotes/{id}",
    operation_id = "get_market_quote",
    tag = "market",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "行情报价 UUID")),
    responses(
        (status = 200, description = "行情报价详情", body = MarketQuoteResponse),
        AuthFailed,
        MarketQuoteNotFound,
        InvalidMarketQuoteId
    )
)]
pub(crate) async fn get_market_quote(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<Json<MarketQuoteResponse>, HttpError> {
    let id = parse_market_quote_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .market_service
        .get(id)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `PATCH /api/v1/market/quotes/{id}`。
///
/// # Errors
///
/// 当 ID 或 JSON 格式非法、请求为空、字段校验失败或行情报价不存在时返回 HTTP
/// 错误。
#[utoipa::path(
    patch,
    path = "/market/quotes/{id}",
    operation_id = "update_market_quote",
    tag = "market",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "行情报价 UUID")),
    request_body = UpdateMarketQuoteRequest,
    responses(
        (status = 200, description = "行情报价更新成功", body = MarketQuoteResponse),
        AuthFailed,
        MarketQuoteNotFound,
        InvalidRequestBody
    )
)]
pub(crate) async fn update_market_quote(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Extension(principal): Extension<AuthPrincipal>,
    Path(raw_id): Path<String>,
    payload: Result<Json<UpdateMarketQuoteRequest>, JsonRejection>,
) -> Result<Json<MarketQuoteResponse>, HttpError> {
    principal
        .require_service()
        .map_err(|error| HttpError::new(error, locale))?;
    let id = parse_market_quote_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .market_service
        .update(id, request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `DELETE /api/v1/market/quotes/{id}`。
///
/// # Errors
///
/// 当 ID 非法或行情报价不存在时返回 HTTP 错误。
#[utoipa::path(
    delete,
    path = "/market/quotes/{id}",
    operation_id = "delete_market_quote",
    tag = "market",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "行情报价 UUID")),
    responses(
        (status = 204, description = "行情报价删除成功"),
        AuthFailed,
        MarketQuoteNotFound,
        InvalidMarketQuoteId
    )
)]
pub(crate) async fn delete_market_quote(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Extension(principal): Extension<AuthPrincipal>,
    Path(raw_id): Path<String>,
) -> Result<StatusCode, HttpError> {
    principal
        .require_service()
        .map_err(|error| HttpError::new(error, locale))?;
    let id = parse_market_quote_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .market_service
        .delete(id)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok(StatusCode::NO_CONTENT)
}

/// 处理 `GET /api/v1/market/exchange/ticker`。
///
/// 代理币安公开行情接口返回实时报价，供行情页默认展示 `BTC-USDT`；交易代码
/// 缺省为 `BTC-USDT`。
///
/// # Errors
///
/// 查询参数无法反序列化或交易代码非法时返回 `422`；行情源不可达或响应异常时
/// 返回 `502`。
#[utoipa::path(
    get,
    path = "/market/exchange/ticker",
    operation_id = "get_exchange_ticker",
    tag = "market",
    params(ExchangeTickerQuery),
    responses(
        (status = 200, description = "交易所实时行情", body = ExchangeTicker),
        InvalidQueryParams,
        ExchangeUnavailable
    )
)]
pub(crate) async fn get_exchange_ticker(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ExchangeTickerQuery>, QueryRejection>,
) -> Result<Json<ExchangeTicker>, HttpError> {
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    state
        .exchange_service
        .ticker(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `GET /api/v1/market/exchange/klines`。
///
/// 代理币安公开 K 线接口返回指定周期的行情序列，供行情页默认展示 `BTC-USDT`
/// 的 1 分钟、5 分钟和 1 小时行情图；交易代码缺省为 `BTC-USDT`，周期缺省为
/// `1m`。
///
/// # Errors
///
/// 查询参数无法反序列化、交易代码非法或 K 线数量越界时返回 `422`；行情源
/// 不可达或响应异常时返回 `502`。
#[utoipa::path(
    get,
    path = "/market/exchange/klines",
    operation_id = "get_exchange_klines",
    tag = "market",
    params(ExchangeKlineQuery),
    responses(
        (status = 200, description = "交易所 K 线序列", body = ExchangeKlineSeries),
        InvalidQueryParams,
        ExchangeUnavailable
    )
)]
pub(crate) async fn get_exchange_klines(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ExchangeKlineQuery>, QueryRejection>,
) -> Result<Json<ExchangeKlineSeries>, HttpError> {
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    state
        .exchange_service
        .klines(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `GET /api/v1/market/exchange/depth`。
///
/// 代理币安公开盘口接口，默认返回 `BTC-USDT` 的 20 档买卖盘。
///
/// # Errors
///
/// 查询参数无法反序列化、交易代码非法或档位不受支持时返回 `422`；行情源
/// 不可达或响应异常时返回 `502`。
#[utoipa::path(
    get,
    path = "/market/exchange/depth",
    operation_id = "get_exchange_depth",
    tag = "market",
    params(ExchangeOrderBookQuery),
    responses(
        (status = 200, description = "交易所盘口快照", body = ExchangeOrderBook),
        InvalidQueryParams,
        ExchangeUnavailable
    )
)]
pub(crate) async fn get_exchange_depth(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ExchangeOrderBookQuery>, QueryRejection>,
) -> Result<Json<ExchangeOrderBook>, HttpError> {
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    state
        .exchange_service
        .order_book(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `GET /api/v1/market/exchange/latency`。
///
/// 并发探测币安、OKX、Bybit、Coinbase、Kraken 公开接口的网络延迟，供客户端
/// 右下角网络状态面板展示。
#[utoipa::path(
    get,
    path = "/market/exchange/latency",
    operation_id = "get_exchange_latency",
    tag = "market",
    responses(
        (status = 200, description = "各交易所网络延迟", body = ExchangeLatencyList)
    )
)]
pub(crate) async fn get_exchange_latency(
    State(state): State<AppState>,
) -> Json<ExchangeLatencyList> {
    Json(state.exchange_service.exchange_latencies().await)
}

/// 处理 `POST /api/v1/market/exchange/binance/positions`。
///
/// 使用调用方提交的币安 API Key/Secret 在服务端签名请求币安合约账户仓位接口，
/// 返回当前非零仓位。凭证仅用于本次请求，不落库也不写日志。
///
/// # Errors
///
/// 认证失败、JSON 请求体非法、API Key/Secret 为空或过长、币安凭证无效/无权限
/// 时返回 `422`；币安接口不可达或响应异常时返回 `502`。
#[utoipa::path(
    post,
    path = "/market/exchange/binance/positions",
    operation_id = "get_exchange_binance_positions",
    tag = "market",
    security(("bearer_auth" = [])),
    request_body = BinanceAccountPositionsRequest,
    responses(
        (status = 200, description = "币安合约账户当前仓位", body = BinancePositionList),
        AuthFailed,
        InvalidRequestBody,
        ExchangeUnavailable
    )
)]
pub(crate) async fn get_exchange_binance_positions(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<BinanceAccountPositionsRequest>, JsonRejection>,
) -> Result<Json<BinancePositionList>, HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .exchange_service
        .binance_positions(request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `GET /api/v1/market/exchange/egress-ip`。
///
/// 返回服务端访问交易所当前使用的出口 IP，便于用户配置交易所 API 白名单。
///
/// # Errors
///
/// 出口 IP 探测服务不可达时返回 `502`。
#[utoipa::path(
    get,
    path = "/market/exchange/egress-ip",
    operation_id = "get_exchange_egress_ip",
    tag = "market",
    responses(
        (status = 200, description = "当前交易所请求出口 IP", body = ExchangeEgressIp),
        ExchangeUnavailable
    )
)]
pub(crate) async fn get_exchange_egress_ip(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
) -> Result<Json<ExchangeEgressIp>, HttpError> {
    state
        .exchange_service
        .egress_ip()
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/market/exchange/subaccounts/overview`。
///
/// 使用调用方提交的交易所子账户 API 凭证在服务端查询手续费率与收益概览。
/// 凭证仅用于本次请求，不落库也不写日志。
///
/// # Errors
///
/// 认证失败、请求体非法、凭证为空或过长、交易所拒绝凭证时返回 `422`；
/// 交易所接口不可达或响应异常时返回 `502`。
#[utoipa::path(
    post,
    path = "/market/exchange/subaccounts/overview",
    operation_id = "get_exchange_subaccount_overview",
    tag = "market",
    security(("bearer_auth" = [])),
    request_body = ExchangeAccountOverviewRequest,
    responses(
        (status = 200, description = "交易所子账户手续费率与收益概览", body = ExchangeAccountOverview),
        AuthFailed,
        InvalidRequestBody,
        ExchangeUnavailable
    )
)]
pub(crate) async fn get_exchange_subaccount_overview(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<ExchangeAccountOverviewRequest>, JsonRejection>,
) -> Result<Json<ExchangeAccountOverview>, HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .exchange_service
        .account_overview(request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/market/exchange/subaccounts/profit-history`。
///
/// 查询指定交易所子账户在最近一天 / 一周 / 一月 / 一年内的累计收益波动曲线。
///
/// # Errors
///
/// 请求体非法、凭证为空或过长、交易所拒绝请求或上游不可达时返回 HTTP 错误。
#[utoipa::path(
    post,
    path = "/market/exchange/subaccounts/profit-history",
    operation_id = "get_exchange_subaccount_profit_history",
    tag = "market",
    security(("bearer_auth" = [])),
    request_body = ExchangeProfitHistoryRequest,
    responses(
        (status = 200, description = "交易所子账户收益波动历史", body = ExchangeProfitHistory),
        AuthFailed,
        InvalidRequestBody,
        ExchangeUnavailable
    )
)]
pub(crate) async fn get_exchange_subaccount_profit_history(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Extension(principal): Extension<AuthPrincipal>,
    payload: Result<Json<ExchangeProfitHistoryRequest>, JsonRejection>,
) -> Result<Json<ExchangeProfitHistory>, HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    // 收益缓存按调用主体隔离：共享 Token 与不同登录用户互不可见。
    let owner = match principal {
        AuthPrincipal::ServiceToken => ProfitHistoryOwner::Service,
        AuthPrincipal::User(user_id) => ProfitHistoryOwner::User(user_id),
    };
    state
        .exchange_service
        .profit_history(request, owner)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `GET /api/v1/market/exchange/proxy-setting`。
///
/// 返回当前交易所请求代理开关与代理地址。
///
/// # Errors
///
/// 认证失败或读取配置失败时返回 HTTP 错误。
#[utoipa::path(
    get,
    path = "/market/exchange/proxy-setting",
    operation_id = "get_exchange_proxy_setting",
    tag = "market",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "交易所请求代理配置", body = ExchangeProxySetting),
        AuthFailed,
        InternalFailure
    )
)]
pub(crate) async fn get_exchange_proxy_setting(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
) -> Result<Json<ExchangeProxySetting>, HttpError> {
    state
        .exchange_service
        .exchange_proxy_setting()
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `PUT /api/v1/market/exchange/proxy-setting`。
///
/// 更新交易所请求代理开关与地址并立即生效；关闭时所有交易所请求一律直连。
///
/// # Errors
///
/// 请求体非法、代理地址无效、认证失败或持久化失败时返回 HTTP 错误。
#[utoipa::path(
    put,
    path = "/market/exchange/proxy-setting",
    operation_id = "update_exchange_proxy_setting",
    tag = "market",
    security(("bearer_auth" = [])),
    request_body = UpdateExchangeProxySettingRequest,
    responses(
        (status = 200, description = "更新后的交易所请求代理配置", body = ExchangeProxySetting),
        AuthFailed,
        InvalidRequestBody,
        InternalFailure
    )
)]
pub(crate) async fn update_exchange_proxy_setting(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<UpdateExchangeProxySettingRequest>, JsonRejection>,
) -> Result<Json<ExchangeProxySetting>, HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .exchange_service
        .update_exchange_proxy_setting(request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

fn parse_market_quote_id(raw_id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw_id)
        .map_err(|_| AppError::validation("id", ValidationIssue::MarketQuoteIdInvalid))
}
