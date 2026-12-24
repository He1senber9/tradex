//! `/api/v1/backtests` 回测路由。

use crate::{http::handlers::backtest_handler, state::AppState};
use axum::{Router, routing::get};

/// 构建需要鉴权的回测路由树。
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/backtests",
            get(backtest_handler::list_backtests).post(backtest_handler::run_backtest),
        )
        .route("/backtests/{id}", get(backtest_handler::get_backtest))
}
