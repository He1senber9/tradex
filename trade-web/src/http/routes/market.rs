//! `/api/v1/market` 行情报价路由。

use axum::{Router, routing::get};

use crate::{http::handlers::market_handler, state::AppState};

/// 构建行情报价路由树。
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/market/quotes",
            get(market_handler::list_market_quotes).post(market_handler::create_market_quote),
        )
        .route(
            "/market/quotes/{id}",
            get(market_handler::get_market_quote)
                .patch(market_handler::update_market_quote)
                .delete(market_handler::delete_market_quote),
        )
}
