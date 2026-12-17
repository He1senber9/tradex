//! HTTP 层持仓资源的 Axum handler。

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
    models::position::{
        CreatePositionRequest, ListPositionsQuery, PositionPage, PositionResponse,
        UpdatePositionRequest,
    },
    state::AppState,
};

/// 处理 `GET /api/v1/positions`。
///
/// # Errors
///
/// 当查询参数无法反序列化、分页范围非法或仓储查询失败时返回 HTTP 错误。
#[utoipa::path(
    get,
    path = "/positions",
    operation_id = "list_positions",
    tag = "positions",
    security(("bearer_auth" = [])),
    params(ListPositionsQuery),
    responses(
        (status = 200, description = "持仓分页列表", body = PositionPage),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 422, description = "查询参数无效", body = crate::http::error::ErrorBody),
        (status = 500, description = "服务器内部错误", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn list_positions(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ListPositionsQuery>, QueryRejection>,
) -> Result<Json<PositionPage>, HttpError> {
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    state
        .position_service
        .list(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/positions`。
///
/// # Errors
///
/// 当 JSON 请求体格式错误、所属用户不存在、字段校验失败、持仓重复或数据库操作
/// 失败时返回 HTTP 错误。
#[utoipa::path(
    post,
    path = "/positions",
    operation_id = "create_position",
    tag = "positions",
    security(("bearer_auth" = [])),
    request_body = CreatePositionRequest,
    responses(
        (status = 201, description = "持仓创建成功", body = PositionResponse),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "所属用户不存在", body = crate::http::error::ErrorBody),
        (status = 409, description = "持仓已存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "请求字段无效", body = crate::http::error::ErrorBody),
        (status = 500, description = "服务器内部错误", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn create_position(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<CreatePositionRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<PositionResponse>), HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    let position = state
        .position_service
        .create(request)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok((StatusCode::CREATED, Json(position)))
}

/// 处理 `GET /api/v1/positions/{id}`。
///
/// # Errors
///
/// ID 不是合法 UUID 时返回 `422`；持仓不存在或已删除时返回 `404`。
#[utoipa::path(
    get,
    path = "/positions/{id}",
    operation_id = "get_position",
    tag = "positions",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "持仓 UUID")),
    responses(
        (status = 200, description = "持仓详情", body = PositionResponse),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "持仓不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "持仓 ID 格式无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn get_position(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<Json<PositionResponse>, HttpError> {
    let id = parse_position_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .position_service
        .get(id)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `PATCH /api/v1/positions/{id}`。
///
/// # Errors
///
/// 当 ID 或 JSON 格式非法、请求为空、字段校验失败或持仓不存在时返回 HTTP 错误。
#[utoipa::path(
    patch,
    path = "/positions/{id}",
    operation_id = "update_position",
    tag = "positions",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "持仓 UUID")),
    request_body = UpdatePositionRequest,
    responses(
        (status = 200, description = "持仓更新成功", body = PositionResponse),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "持仓不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "请求字段无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn update_position(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
    payload: Result<Json<UpdatePositionRequest>, JsonRejection>,
) -> Result<Json<PositionResponse>, HttpError> {
    let id = parse_position_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .position_service
        .update(id, request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `DELETE /api/v1/positions/{id}`。
///
/// # Errors
///
/// 当 ID 非法或持仓不存在时返回 HTTP 错误。
#[utoipa::path(
    delete,
    path = "/positions/{id}",
    operation_id = "delete_position",
    tag = "positions",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "持仓 UUID")),
    responses(
        (status = 204, description = "持仓删除成功"),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "持仓不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "持仓 ID 格式无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn delete_position(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<StatusCode, HttpError> {
    let id = parse_position_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .position_service
        .delete(id)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok(StatusCode::NO_CONTENT)
}

fn parse_position_id(raw_id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw_id)
        .map_err(|_| AppError::validation("id", ValidationIssue::PositionIdInvalid))
}
