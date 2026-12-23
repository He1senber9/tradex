//! 策略模板网关实现。

use uuid::Uuid;

use trade_contract::models::strategy_template::{
    CreateStrategyTemplateRequest, StrategyTemplatePage, StrategyTemplateResponse,
    UpdateStrategyTemplateRequest,
};

use crate::gateway::{GatewayError, StrategyTemplateGateway};

use super::HttpGateway;

impl StrategyTemplateGateway for HttpGateway {
    fn list_strategy_templates(
        &self,
        page: u32,
        page_size: u32,
    ) -> Result<StrategyTemplatePage, GatewayError> {
        self.get(&format!(
            "/strategy-templates?page={page}&page_size={page_size}"
        ))
    }

    fn create_strategy_template(
        &self,
        request: CreateStrategyTemplateRequest,
    ) -> Result<StrategyTemplateResponse, GatewayError> {
        self.send_json(reqwest::Method::POST, "/strategy-templates", &request, 201)
    }

    fn update_strategy_template(
        &self,
        id: Uuid,
        request: UpdateStrategyTemplateRequest,
    ) -> Result<StrategyTemplateResponse, GatewayError> {
        self.send_json(
            reqwest::Method::PATCH,
            &format!("/strategy-templates/{id}"),
            &request,
            200,
        )
    }

    fn delete_strategy_template(&self, id: Uuid) -> Result<(), GatewayError> {
        self.delete(&format!("/strategy-templates/{id}"))
    }
}
