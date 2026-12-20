//! `/api/v1` 认证路由。

use axum::{
    Router,
    routing::{get, post},
};

use crate::{http::handlers::auth_handler, state::AppState};

/// 构建公开认证路由树。
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/register", post(auth_handler::register_user))
        .route("/auth/login", post(auth_handler::login))
}

/// 构建需要 Bearer 认证的认证路由树。
pub(crate) fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/auth/logout", post(auth_handler::logout))
        .route("/auth/me", get(auth_handler::current_user))
}
