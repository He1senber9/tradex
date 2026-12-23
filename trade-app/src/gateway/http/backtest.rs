//! 策略回测网关实现。

use trade_contract::models::backtest::{BacktestResponse, CreateBacktestRequest};

use crate::gateway::{BacktestGateway, GatewayError};

use super::HttpGateway;

impl BacktestGateway for HttpGateway {
    fn run_backtest(
        &self,
        request: CreateBacktestRequest,
    ) -> Result<BacktestResponse, GatewayError> {
        self.send_json(reqwest::Method::POST, "/backtests", &request, 200)
    }
}
