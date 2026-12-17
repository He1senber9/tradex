//! HTTP 层认证相关 handler。

use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
    http::StatusCode,
};

use crate::{
    http::error::{HttpError, from_json_rejection},
    i18n::Locale,
    models::user::{RegisterUserRequest, UserResponse},
    state::AppState,
};

/// 处理 `POST /api/v1/auth/register`。
///
/// 注册接口保持公开，成功后返回 `201 Created` 和公开用户信息。密码和密码哈希
/// 不会出现在响应中。
///
/// # Errors
///
/// 当 JSON 请求体格式错误、字段校验失败、邮箱已存在、密码哈希失败或数据库操作
/// 失败时返回 HTTP 错误。
#[utoipa::path(
    post,
    path = "/auth/register",
    operation_id = "register_user",
    tag = "auth",
    request_body = RegisterUserRequest,
    responses(
        (status = 201, description = "用户注册成功", body = UserResponse),
        (status = 409, description = "邮箱已存在", body = crate::http::error::ErrorBody),
        (status = 422, description = "请求字段无效", body = crate::http::error::ErrorBody),
        (status = 500, description = "服务器内部错误", body = crate::http::error::ErrorBody)
    )
)]
pub(crate) async fn register_user(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<RegisterUserRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<UserResponse>), HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    let user = state
        .user_service
        .register(request)
        .await
        .map_err(|error| HttpError::new(error, locale))?;

    Ok((StatusCode::CREATED, Json(user)))
}
