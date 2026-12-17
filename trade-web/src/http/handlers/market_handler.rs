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
    http::error::{HttpError, from_json_rejection, from_query_rejection},
    i18n::Locale,
    models::market::{
        CreateMarketQuoteRequest, ListMarketQuotesQuery, MarketQuotePage, MarketQuoteResponse,
        UpdateMarketQuoteRequest,
    },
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
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 422, description = "查询参数无效", body = crate::http::error::ErrorBody),
        (status = 500, description = "服务器内部错误", body = crate::http::error::ErrorBody)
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
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 409, description = "交易代码已存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "请求字段无效", body = crate::http::error::ErrorBody),
        (status = 500, description = "服务器内部错误", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn create_market_quote(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<CreateMarketQuoteRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<MarketQuoteResponse>), HttpError> {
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
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "行情报价不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "行情报价 ID 格式无效", body = crate::http::error::ErrorBody)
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
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "行情报价不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "请求字段无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn update_market_quote(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
    payload: Result<Json<UpdateMarketQuoteRequest>, JsonRejection>,
) -> Result<Json<MarketQuoteResponse>, HttpError> {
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
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "行情报价不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "行情报价 ID 格式无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn delete_market_quote(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<StatusCode, HttpError> {
    let id = parse_market_quote_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .market_service
        .delete(id)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok(StatusCode::NO_CONTENT)
}

fn parse_market_quote_id(raw_id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw_id)
        .map_err(|_| AppError::validation("id", ValidationIssue::MarketQuoteIdInvalid))
}
