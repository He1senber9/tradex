//! HTTP 存活探针和数据库就绪探针。

use axum::{Json, extract::State, http::StatusCode};
use serde::Serialize;

use crate::state::AppState;

#[derive(Serialize)]
/// 返回给存活和就绪探针的响应结构。
pub(super) struct HealthResponse {
    status: &'static str,
    service: &'static str,
    version: &'static str,
}

/// 存活探针不访问数据库，只表示进程事件循环仍可处理请求。
pub(super) async fn liveness() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "trade-web",
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// 就绪探针访问数据库；错误细节只进入日志，防止泄露连接信息。
pub(super) async fn readiness(State(state): State<AppState>) -> (StatusCode, Json<HealthResponse>) {
    match state.check_readiness().await {
        Ok(()) => (
            StatusCode::OK,
            Json(HealthResponse {
                status: "ready",
                service: "trade-web",
                version: env!("CARGO_PKG_VERSION"),
            }),
        ),
        Err(error) => {
            tracing::error!(error = %error, "readiness check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(HealthResponse {
                    status: "not_ready",
                    service: "trade-web",
                    version: env!("CARGO_PKG_VERSION"),
                }),
            )
        }
    }
}
