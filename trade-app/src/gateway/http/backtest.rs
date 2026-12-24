//! 策略回测网关实现。

use serde::Serialize;
use trade_contract::models::backtest::{BacktestPage, BacktestResponse, CreateBacktestRequest};
use uuid::Uuid;

use crate::gateway::{BacktestGateway, GatewayError};

use super::HttpGateway;

#[derive(Serialize)]
struct BacktestsQuery {
    page: u32,
    page_size: u32,
}

impl BacktestGateway for HttpGateway {
    fn run_backtest(
        &self,
        request: CreateBacktestRequest,
    ) -> Result<BacktestResponse, GatewayError> {
        self.send_json(reqwest::Method::POST, "/backtests", &request, 200)
    }

    fn list_backtests(&self, page: u32, page_size: u32) -> Result<BacktestPage, GatewayError> {
        self.get_query("/backtests", &BacktestsQuery { page, page_size })
    }

    fn get_backtest(&self, id: Uuid) -> Result<BacktestResponse, GatewayError> {
        self.get(&format!("/backtests/{id}"))
    }
}
