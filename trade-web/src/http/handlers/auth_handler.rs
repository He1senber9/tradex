//! HTTP 层认证相关 handler。

use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
    http::StatusCode,
};

use axum::http::{HeaderMap, header};

use crate::{
    error::AppError,
    http::{
        auth::AuthPrincipal,
        error::{HttpError, from_json_rejection},
        error_responses::{
            AuthFailed, EmailExists, InternalFailure, InvalidCredentials, InvalidRequestBody,
            ServiceTokenHasNoUser, UserNotFound,
        },
    },
    i18n::Locale,
    state::AppState,
};
use trade_contract::models::{
    auth::{LoginRequest, LoginResponse},
    user::{RegisterUserRequest, UserResponse},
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
        EmailExists,
        InvalidRequestBody,
        InternalFailure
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

/// 处理 `POST /api/v1/auth/login`。
///
/// 登录成功后签发不透明会话令牌，令牌明文只返回一次，数据库仅保存哈希。
///
/// # Errors
///
/// 当请求体格式错误、邮箱或密码不匹配、密码校验或数据库操作失败时返回 HTTP
/// 错误。
#[utoipa::path(
    post,
    path = "/auth/login",
    operation_id = "login_user",
    tag = "auth",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "登录成功", body = LoginResponse),
        InvalidCredentials,
        InvalidRequestBody,
        InternalFailure
    )
)]
pub(crate) async fn login(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<LoginRequest>, JsonRejection>,
) -> Result<Json<LoginResponse>, HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .auth_service
        .login(request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/auth/logout`。
///
/// 撤销当前 Bearer 令牌对应会话；重复撤单保持幂等成功。
///
/// # Errors
///
/// 缺少合法访问令牌或会话撤销失败时返回 HTTP 错误。
#[utoipa::path(
    post,
    path = "/auth/logout",
    operation_id = "logout_user",
    tag = "auth",
    security(("bearer_auth" = [])),
    responses(
        (status = 204, description = "已退出登录"),
        AuthFailed,
        InternalFailure
    )
)]
pub(crate) async fn logout(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    headers: HeaderMap,
) -> Result<StatusCode, HttpError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
        .map(|(_, token)| token.trim().to_owned())
        .filter(|token| !token.is_empty())
        .ok_or_else(|| HttpError::new(AppError::Unauthorized, locale))?;

    state
        .auth_service
        .logout(&token)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok(StatusCode::NO_CONTENT)
}

/// 处理 `GET /api/v1/auth/me`。
///
/// 返回当前会话令牌对应的登录用户信息；服务 Token 没有用户身份，返回 `403`。
///
/// # Errors
///
/// 使用服务 Token 调用时返回 `403`；用户不存在或数据库查询失败时返回 HTTP 错误。
#[utoipa::path(
    get,
    path = "/auth/me",
    operation_id = "current_user",
    tag = "auth",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "当前登录用户", body = UserResponse),
        AuthFailed,
        ServiceTokenHasNoUser,
        UserNotFound
    )
)]
pub(crate) async fn current_user(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Extension(principal): Extension<AuthPrincipal>,
) -> Result<Json<UserResponse>, HttpError> {
    let user_id = principal
        .user_id()
        .ok_or_else(|| HttpError::new(AppError::Forbidden, locale))?;
    state
        .user_service
        .get(user_id)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}
