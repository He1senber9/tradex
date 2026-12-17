//! `/api/v1/orders` 委托单路由。

use axum::{Router, routing::get};

use crate::{http::handlers::order_handler, state::AppState};

/// 构建委托单路由树。
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/orders",
            get(order_handler::list_orders).post(order_handler::create_order),
        )
        .route(
            "/orders/{id}",
            get(order_handler::get_order)
                .patch(order_handler::update_order)
                .delete(order_handler::delete_order),
        )
}
