//! HTTP 层策略配置资源的 Axum handler。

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
        error::{HttpError, from_json_rejection, from_query_rejection},
        error_responses::{
            AuthFailed, InternalFailure, InvalidQueryParams, InvalidRequestBody, InvalidStrategyId,
            StrategyNameExists, StrategyNotFound,
        },
    },
    i18n::Locale,
    state::AppState,
};
use trade_contract::models::strategy::{
    CreateStrategyRequest, ListStrategiesQuery, StrategyPage, StrategyResponse,
    UpdateStrategyRequest,
};

/// 处理 `GET /api/v1/strategies`。
///
/// # Errors
///
/// 查询参数非法或仓储查询失败时返回 HTTP 错误。
#[utoipa::path(
    get,
    path = "/strategies",
    operation_id = "list_strategies",
    tag = "strategies",
    security(("bearer_auth" = [])),
    params(ListStrategiesQuery),
    responses(
        (status = 200, description = "策略配置分页列表", body = StrategyPage),
        AuthFailed,
        InvalidQueryParams,
        InternalFailure
    )
)]
pub(crate) async fn list_strategies(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ListStrategiesQuery>, QueryRejection>,
) -> Result<Json<StrategyPage>, HttpError> {
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    state
        .strategy_service
        .list(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/strategies`。
///
/// # Errors
///
/// 请求体格式、字段校验、名称冲突或数据库操作失败时返回 HTTP 错误。
#[utoipa::path(
    post,
    path = "/strategies",
    operation_id = "create_strategy",
    tag = "strategies",
    security(("bearer_auth" = [])),
    request_body = CreateStrategyRequest,
    responses(
        (status = 201, description = "策略配置创建成功", body = StrategyResponse),
        AuthFailed,
        StrategyNameExists,
        InvalidRequestBody,
        InternalFailure
    )
)]
pub(crate) async fn create_strategy(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<CreateStrategyRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<StrategyResponse>), HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    let strategy = state
        .strategy_service
        .create(request)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok((StatusCode::CREATED, Json(strategy)))
}

/// 处理 `GET /api/v1/strategies/{id}`。
///
/// # Errors
///
/// ID 非法返回 `422`；策略不存在返回 `404`。
#[utoipa::path(
    get,
    path = "/strategies/{id}",
    operation_id = "get_strategy",
    tag = "strategies",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "策略配置 UUID")),
    responses(
        (status = 200, description = "策略配置详情", body = StrategyResponse),
        AuthFailed,
        StrategyNotFound,
        InvalidStrategyId
    )
)]
pub(crate) async fn get_strategy(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<Json<StrategyResponse>, HttpError> {
    let id = parse_strategy_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .strategy_service
        .get(id)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `PATCH /api/v1/strategies/{id}`。
///
/// # Errors
///
/// ID 或请求体非法、字段校验失败、策略不存在或名称冲突时返回 HTTP 错误。
#[utoipa::path(
    patch,
    path = "/strategies/{id}",
    operation_id = "update_strategy",
    tag = "strategies",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "策略配置 UUID")),
    request_body = UpdateStrategyRequest,
    responses(
        (status = 200, description = "策略配置更新成功", body = StrategyResponse),
        AuthFailed,
        StrategyNotFound,
        StrategyNameExists,
        InvalidRequestBody
    )
)]
pub(crate) async fn update_strategy(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
    payload: Result<Json<UpdateStrategyRequest>, JsonRejection>,
) -> Result<Json<StrategyResponse>, HttpError> {
    let id = parse_strategy_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .strategy_service
        .update(id, request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `DELETE /api/v1/strategies/{id}`。
///
/// # Errors
///
/// ID 非法返回 `422`；策略不存在返回 `404`。
#[utoipa::path(
    delete,
    path = "/strategies/{id}",
    operation_id = "delete_strategy",
    tag = "strategies",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "策略配置 UUID")),
    responses(
        (status = 204, description = "策略配置删除成功"),
        AuthFailed,
        StrategyNotFound,
        InvalidStrategyId
    )
)]
pub(crate) async fn delete_strategy(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<StatusCode, HttpError> {
    let id = parse_strategy_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .strategy_service
        .delete(id)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok(StatusCode::NO_CONTENT)
}

fn parse_strategy_id(raw_id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw_id)
        .map_err(|_| AppError::validation("id", ValidationIssue::StrategyIdInvalid))
}
