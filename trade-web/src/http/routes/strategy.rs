//! `/api/v1/strategies` 策略配置路由。

use axum::{Router, routing::get};

use crate::{http::handlers::strategy_handler, state::AppState};

/// 构建策略配置路由树。
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/strategies",
            get(strategy_handler::list_strategies).post(strategy_handler::create_strategy),
        )
        .route(
            "/strategies/{id}",
            get(strategy_handler::get_strategy)
                .patch(strategy_handler::update_strategy)
                .delete(strategy_handler::delete_strategy),
        )
}
