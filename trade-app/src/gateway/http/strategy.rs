//! 策略配置网关实现。

use uuid::Uuid;

use trade_contract::models::strategy::{
    CreateStrategyRequest, StrategyPage, StrategyResponse, UpdateStrategyRequest,
};

use crate::gateway::{GatewayError, StrategyGateway};

use super::HttpGateway;

impl StrategyGateway for HttpGateway {
    fn list_strategies(&self, page: u32, page_size: u32) -> Result<StrategyPage, GatewayError> {
        self.get(&format!("/strategies?page={page}&page_size={page_size}"))
    }

    fn create_strategy(
        &self,
        request: CreateStrategyRequest,
    ) -> Result<StrategyResponse, GatewayError> {
        self.send_json(reqwest::Method::POST, "/strategies", &request, 201)
    }

    fn update_strategy(
        &self,
        id: Uuid,
        request: UpdateStrategyRequest,
    ) -> Result<StrategyResponse, GatewayError> {
        self.send_json(
            reqwest::Method::PATCH,
            &format!("/strategies/{id}"),
            &request,
            200,
        )
    }

    fn delete_strategy(&self, id: Uuid) -> Result<(), GatewayError> {
        self.delete(&format!("/strategies/{id}"))
    }
}
