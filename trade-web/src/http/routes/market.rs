//! `/api/v1/market` 行情报价路由。

use axum::{
    Router,
    routing::{get, post},
};

use crate::{http::handlers::market_handler, state::AppState};

/// 构建需要鉴权的行情报价路由树。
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
        .route(
            "/market/exchange/binance/positions",
            post(market_handler::get_exchange_binance_positions),
        )
        .route(
            "/market/exchange/subaccounts/overview",
            post(market_handler::get_exchange_subaccount_overview),
        )
        .route(
            "/market/exchange/subaccounts/profit-history",
            post(market_handler::get_exchange_subaccount_profit_history),
        )
        .route(
            "/market/exchange/proxy-setting",
            get(market_handler::get_exchange_proxy_setting)
                .put(market_handler::update_exchange_proxy_setting),
        )
}

/// 构建公开的交易所只读路由树。
///
/// 代理币安公开行情与 K 线，不涉及本地数据，供行情页在未登录状态默认展示
/// `BTC-USDT` 实时报价和多周期行情图。
pub fn exchange_router() -> Router<AppState> {
    Router::new()
        // 行情页默认展示的交易所实时报价（服务端代理币安，不落库）。
        .route(
            "/market/exchange/ticker",
            get(market_handler::get_exchange_ticker),
        )
        // 行情页默认展示的交易所 K 线（服务端代理币安，不落库）。
        .route(
            "/market/exchange/klines",
            get(market_handler::get_exchange_klines),
        )
        // 行情页盘口快照（服务端代理币安，默认 20 档，不落库）。
        .route(
            "/market/exchange/depth",
            get(market_handler::get_exchange_depth),
        )
        // 各交易所网络延迟探测（公开只读）。
        .route(
            "/market/exchange/latency",
            get(market_handler::get_exchange_latency),
        )
        .route(
            "/market/exchange/egress-ip",
            get(market_handler::get_exchange_egress_ip),
        )
}
