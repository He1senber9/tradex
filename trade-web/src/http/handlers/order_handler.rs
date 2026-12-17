//! HTTP 层委托单资源的 Axum handler。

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
    models::order::{
        CreateOrderRequest, ListOrdersQuery, OrderPage, OrderResponse, UpdateOrderRequest,
    },
    state::AppState,
};

/// 处理 `GET /api/v1/orders`。
///
/// # Errors
///
/// 当查询参数无法反序列化、分页范围非法或仓储查询失败时返回 HTTP 错误。
#[utoipa::path(
    get,
    path = "/orders",
    operation_id = "list_orders",
    tag = "orders",
    security(("bearer_auth" = [])),
    params(ListOrdersQuery),
    responses(
        (status = 200, description = "委托单分页列表", body = OrderPage),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 422, description = "查询参数无效", body = crate::http::error::ErrorBody),
        (status = 500, description = "服务器内部错误", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn list_orders(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ListOrdersQuery>, QueryRejection>,
) -> Result<Json<OrderPage>, HttpError> {
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    state
        .order_service
        .list(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/orders`。
///
/// # Errors
///
/// 当 JSON 请求体格式错误、所属用户不存在、字段校验失败或数据库操作失败时返回
/// HTTP 错误。
#[utoipa::path(
    post,
    path = "/orders",
    operation_id = "create_order",
    tag = "orders",
    security(("bearer_auth" = [])),
    request_body = CreateOrderRequest,
    responses(
        (status = 201, description = "委托单创建成功", body = OrderResponse),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "所属用户不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "请求字段无效", body = crate::http::error::ErrorBody),
        (status = 500, description = "服务器内部错误", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn create_order(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<CreateOrderRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<OrderResponse>), HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    let order = state
        .order_service
        .create(request)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok((StatusCode::CREATED, Json(order)))
}

/// 处理 `GET /api/v1/orders/{id}`。
///
/// # Errors
///
/// ID 不是合法 UUID 时返回 `422`；委托单不存在或已删除时返回 `404`。
#[utoipa::path(
    get,
    path = "/orders/{id}",
    operation_id = "get_order",
    tag = "orders",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "委托单 UUID")),
    responses(
        (status = 200, description = "委托单详情", body = OrderResponse),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "委托单不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "委托单 ID 格式无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn get_order(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<Json<OrderResponse>, HttpError> {
    let id = parse_order_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .order_service
        .get(id)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `PATCH /api/v1/orders/{id}`。
///
/// # Errors
///
/// 当 ID 或 JSON 格式非法、状态变更非法或委托单不存在时返回 HTTP 错误。
#[utoipa::path(
    patch,
    path = "/orders/{id}",
    operation_id = "update_order",
    tag = "orders",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "委托单 UUID")),
    request_body = UpdateOrderRequest,
    responses(
        (status = 200, description = "委托单更新成功", body = OrderResponse),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "委托单不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "状态变更无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn update_order(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
    payload: Result<Json<UpdateOrderRequest>, JsonRejection>,
) -> Result<Json<OrderResponse>, HttpError> {
    let id = parse_order_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .order_service
        .update_status(id, request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `DELETE /api/v1/orders/{id}`。
///
/// # Errors
///
/// 当 ID 非法或委托单不存在时返回 HTTP 错误。
#[utoipa::path(
    delete,
    path = "/orders/{id}",
    operation_id = "delete_order",
    tag = "orders",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "委托单 UUID")),
    responses(
        (status = 204, description = "委托单删除成功"),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "委托单不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "委托单 ID 格式无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn delete_order(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<StatusCode, HttpError> {
    let id = parse_order_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .order_service
        .delete(id)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok(StatusCode::NO_CONTENT)
}

fn parse_order_id(raw_id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw_id).map_err(|_| AppError::validation("id", ValidationIssue::OrderIdInvalid))
}
