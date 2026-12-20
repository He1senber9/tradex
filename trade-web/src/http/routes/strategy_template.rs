//! `/api/v1/strategy-templates` 策略模板路由。

use axum::{Router, routing::get};

use crate::{http::handlers::strategy_template_handler, state::AppState};

/// 构建策略模板路由树。
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/strategy-templates",
            get(strategy_template_handler::list_strategy_templates)
                .post(strategy_template_handler::create_strategy_template),
        )
        .route(
            "/strategy-templates/{id}",
            get(strategy_template_handler::get_strategy_template)
                .patch(strategy_template_handler::update_strategy_template)
                .delete(strategy_template_handler::delete_strategy_template),
        )
}
