//! 行情报价与交易所行情网关实现。

use uuid::Uuid;

use trade_contract::models::{
    exchange_account::ExchangeEgressIp,
    market::{
        CreateMarketQuoteRequest, ExchangeKlineSeries, ExchangeLatencyList, ExchangeOrderBook,
        ExchangeTicker, MarketQuotePage, MarketQuoteResponse, UpdateMarketQuoteRequest,
    },
};
use trade_domain::models::market::{ExchangeMarket, KlineInterval};

use crate::gateway::{GatewayError, MarketGateway};

use super::HttpGateway;

impl MarketGateway for HttpGateway {
    fn list_market_quotes(
        &self,
        page: u32,
        page_size: u32,
    ) -> Result<MarketQuotePage, GatewayError> {
        self.get(&format!("/market/quotes?page={page}&page_size={page_size}"))
    }

    fn exchange_ticker(
        &self,
        exchange: ExchangeMarket,
        symbol: &str,
    ) -> Result<ExchangeTicker, GatewayError> {
        // 通过 query 传递交易代码，由 reqwest 负责转义，避免拼接非法 URL。
        self.get_query(
            "/market/exchange/ticker",
            &[("exchange", exchange.as_str()), ("symbol", symbol)],
        )
    }

    fn exchange_klines(
        &self,
        exchange: ExchangeMarket,
        symbol: &str,
        interval: KlineInterval,
        limit: u32,
    ) -> Result<ExchangeKlineSeries, GatewayError> {
        let limit = limit.to_string();
        self.get_query(
            "/market/exchange/klines",
            &[
                ("exchange", exchange.as_str()),
                ("symbol", symbol),
                ("interval", interval.as_str()),
                ("limit", limit.as_str()),
            ],
        )
    }

    fn exchange_depth(
        &self,
        exchange: ExchangeMarket,
        symbol: &str,
        limit: u32,
    ) -> Result<ExchangeOrderBook, GatewayError> {
        let limit = limit.to_string();
        self.get_query(
            "/market/exchange/depth",
            &[
                ("exchange", exchange.as_str()),
                ("symbol", symbol),
                ("limit", limit.as_str()),
            ],
        )
    }

    fn exchange_latency(&self) -> Result<ExchangeLatencyList, GatewayError> {
        self.get("/market/exchange/latency")
    }

    fn exchange_egress_ip(&self) -> Result<ExchangeEgressIp, GatewayError> {
        self.get("/market/exchange/egress-ip")
    }

    fn create_market_quote(
        &self,
        request: CreateMarketQuoteRequest,
    ) -> Result<MarketQuoteResponse, GatewayError> {
        self.send_json(reqwest::Method::POST, "/market/quotes", &request, 201)
    }

    fn update_market_quote(
        &self,
        id: Uuid,
        request: UpdateMarketQuoteRequest,
    ) -> Result<MarketQuoteResponse, GatewayError> {
        self.send_json(
            reqwest::Method::PATCH,
            &format!("/market/quotes/{id}"),
            &request,
            200,
        )
    }

    fn delete_market_quote(&self, id: Uuid) -> Result<(), GatewayError> {
        self.delete(&format!("/market/quotes/{id}"))
    }
}
