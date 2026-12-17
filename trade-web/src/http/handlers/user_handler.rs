//! HTTP 层用户资源的 Axum handler。
//!
//! 每个函数对应一个 HTTP 方法和资源路径。参数提取失败会被显式转换为
//! [`HttpError`]，从而保持统一的 JSON 错误响应。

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
    models::user::{CreateUserRequest, ListUsersQuery, UpdateUserRequest, UserPage, UserResponse},
    state::AppState,
};

/// 处理 `GET /api/v1/users`。
///
/// 查询参数缺失时由 `ListUsersQuery::default` 提供默认分页值；参数格式错误时
/// 返回 `422`。实际分页边界检查位于业务层。
///
/// # Errors
///
/// 当查询参数无法反序列化、分页范围非法或仓储查询失败时返回 HTTP 错误。
#[utoipa::path(
    get,
    path = "/users",
    operation_id = "list_users",
    tag = "users",
    security(("bearer_auth" = [])),
    params(ListUsersQuery),
    responses(
        (status = 200, description = "用户分页列表", body = UserPage),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 422, description = "查询参数无效", body = crate::http::error::ErrorBody),
        (status = 500, description = "服务器内部错误", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn list_users(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ListUsersQuery>, QueryRejection>,
) -> Result<Json<UserPage>, HttpError> {
    // Axum 默认拒绝会产生纯文本响应，这里转换为项目统一的 JSON 错误格式。
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    // 响应 DTO 已在 service 层生成，handler 不做数据库字段映射。
    state
        .user_service
        .list(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/users`。
///
/// 创建成功后返回 `201 Created` 和完整用户响应。
///
/// # Errors
///
/// 当 JSON 请求体格式错误、字段校验失败、邮箱冲突或数据库操作失败时返回 HTTP
/// 错误。
#[utoipa::path(
    post,
    path = "/users",
    operation_id = "create_user",
    tag = "users",
    security(("bearer_auth" = [])),
    request_body = CreateUserRequest,
    responses(
        (status = 201, description = "用户创建成功", body = UserResponse),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 409, description = "邮箱已存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "请求字段无效", body = crate::http::error::ErrorBody),
        (status = 500, description = "服务器内部错误", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn create_user(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<CreateUserRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<UserResponse>), HttpError> {
    // JSON 内容类型、语法和字段结构错误统一转换为 422 校验错误。
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    let user = state
        .user_service
        .create(request)
        .await
        .map_err(|error| HttpError::new(error, locale))?;

    Ok((StatusCode::CREATED, Json(user)))
}

/// 处理 `GET /api/v1/users/{id}`。
///
/// # Errors
///
/// ID 不是合法 UUID 时返回 `422`；用户不存在或已删除时返回 `404`。
#[utoipa::path(
    get,
    path = "/users/{id}",
    operation_id = "get_user",
    tag = "users",
    security(("bearer_auth" = [])),
    params(
        ("id" = String, Path, description = "用户 UUID")
    ),
    responses(
        (status = 200, description = "用户详情", body = UserResponse),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "用户不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "用户 ID 格式无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn get_user_by_id(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<Json<UserResponse>, HttpError> {
    let id = parse_user_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .user_service
        .get(id)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `PATCH /api/v1/users/{id}`。
///
/// 使用 PATCH 表达局部更新，未提供的字段保持不变。
///
/// # Errors
///
/// 当 ID 或 JSON 格式非法、请求为空、字段校验失败、邮箱冲突或用户不存在时返回
/// HTTP 错误。
#[utoipa::path(
    patch,
    path = "/users/{id}",
    operation_id = "update_user",
    tag = "users",
    security(("bearer_auth" = [])),
    params(
        ("id" = String, Path, description = "用户 UUID")
    ),
    request_body = UpdateUserRequest,
    responses(
        (status = 200, description = "用户更新成功", body = UserResponse),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "用户不存在", body = crate::http::error::ErrorBody),
        (status = 409, description = "邮箱已存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "请求字段无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn update_user(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
    payload: Result<Json<UpdateUserRequest>, JsonRejection>,
) -> Result<Json<UserResponse>, HttpError> {
    // 先验证路径资源标识，再解析请求体；两者失败都不进入业务层。
    let id = parse_user_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;

    state
        .user_service
        .update(id, request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `DELETE /api/v1/users/{id}`。
///
/// 删除在仓储层实现为软删除，成功时返回无响应体的 `204 No Content`。
///
/// # Errors
///
/// 当 ID 非法或用户不存在时返回 HTTP 错误。
#[utoipa::path(
    delete,
    path = "/users/{id}",
    operation_id = "delete_user",
    tag = "users",
    security(("bearer_auth" = [])),
    params(
        ("id" = String, Path, description = "用户 UUID")
    ),
    responses(
        (status = 204, description = "用户删除成功"),
        (status = 401, description = "认证失败", body = crate::http::error::ErrorBody),
        (status = 404, description = "用户不存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "用户 ID 格式无效", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn delete_user(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<StatusCode, HttpError> {
    let id = parse_user_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    // 重复删除会返回 404，而不是伪装成成功，便于调用方发现状态变化。
    state
        .user_service
        .delete(id)
        .await
        .map_err(|error| HttpError::new(error, locale))?;

    Ok(StatusCode::NO_CONTENT)
}

/// 把字符串路径参数严格解析为 UUID。
fn parse_user_id(raw_id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw_id).map_err(|_| AppError::validation("id", ValidationIssue::UserIdInvalid))
}
