//! `/api/v1` 认证路由。

use axum::{Router, routing::post};

use crate::{http::handlers::auth_handler, state::AppState};

/// 构建公开认证路由树。
pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/auth/register", post(auth_handler::register_user))
}
