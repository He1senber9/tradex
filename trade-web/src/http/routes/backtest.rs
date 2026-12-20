//! `/api/v1/backtests` 回测路由。

use crate::{http::handlers::backtest_handler, state::AppState};
use axum::{Router, routing::post};

/// 构建需要鉴权的回测路由树。
pub fn router() -> Router<AppState> {
    Router::new().route("/backtests", post(backtest_handler::run_backtest))
}
