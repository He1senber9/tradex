//! `/api/v1/positions` 持仓路由。

use axum::{Router, routing::get};

use crate::{http::handlers::position_handler, state::AppState};

/// 构建持仓路由树。
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/positions",
            get(position_handler::list_positions).post(position_handler::create_position),
        )
        .route(
            "/positions/{id}",
            get(position_handler::get_position)
                .patch(position_handler::update_position)
                .delete(position_handler::delete_position),
        )
}
