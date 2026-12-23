//! 持仓管理网关实现。

use uuid::Uuid;

use trade_contract::models::{
    binance::{BinanceAccountPositionsRequest, BinancePositionList},
    position::{CreatePositionRequest, PositionPage, PositionResponse, UpdatePositionRequest},
};

use crate::gateway::{GatewayError, PositionGateway};

use super::HttpGateway;

impl PositionGateway for HttpGateway {
    fn list_positions(
        &self,
        page: u32,
        page_size: u32,
        user_id: Option<Uuid>,
    ) -> Result<PositionPage, GatewayError> {
        let filter = user_id.map_or_else(String::new, |id| format!("&user_id={id}"));
        self.get(&format!(
            "/positions?page={page}&page_size={page_size}{filter}"
        ))
    }

    fn create_position(
        &self,
        request: CreatePositionRequest,
    ) -> Result<PositionResponse, GatewayError> {
        self.send_json(reqwest::Method::POST, "/positions", &request, 201)
    }

    fn update_position(
        &self,
        id: Uuid,
        request: UpdatePositionRequest,
    ) -> Result<PositionResponse, GatewayError> {
        self.send_json(
            reqwest::Method::PATCH,
            &format!("/positions/{id}"),
            &request,
            200,
        )
    }

    fn delete_position(&self, id: Uuid) -> Result<(), GatewayError> {
        self.delete(&format!("/positions/{id}"))
    }

    fn binance_positions(
        &self,
        request: BinanceAccountPositionsRequest,
    ) -> Result<BinancePositionList, GatewayError> {
        self.send_json(
            reqwest::Method::POST,
            "/market/exchange/binance/positions",
            &request,
            200,
        )
    }
}
