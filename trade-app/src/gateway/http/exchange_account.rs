//! 交易所子账户概览网关实现。

use trade_contract::models::exchange_account::{
    ExchangeAccountOverview, ExchangeAccountOverviewRequest, ExchangeProfitHistory,
    ExchangeProfitHistoryRequest, ExchangeProxySetting, UpdateExchangeProxySettingRequest,
};

use crate::gateway::{ExchangeAccountGateway, GatewayError};

use super::HttpGateway;

impl ExchangeAccountGateway for HttpGateway {
    fn exchange_account_overview(
        &self,
        request: ExchangeAccountOverviewRequest,
    ) -> Result<ExchangeAccountOverview, GatewayError> {
        self.send_json(
            reqwest::Method::POST,
            "/market/exchange/subaccounts/overview",
            &request,
            200,
        )
    }

    fn exchange_account_profit_history(
        &self,
        request: ExchangeProfitHistoryRequest,
    ) -> Result<ExchangeProfitHistory, GatewayError> {
        self.send_json(
            reqwest::Method::POST,
            "/market/exchange/subaccounts/profit-history",
            &request,
            200,
        )
    }

    fn update_exchange_proxy_setting(
        &self,
        request: UpdateExchangeProxySettingRequest,
    ) -> Result<ExchangeProxySetting, GatewayError> {
        self.send_json(
            reqwest::Method::PUT,
            "/market/exchange/proxy-setting",
            &request,
            200,
        )
    }
}
