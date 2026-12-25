//! 委托单只读查询网关实现。

use trade_contract::models::order::OrderPage;
use trade_domain::models::order::OrderStatus;

use crate::gateway::{GatewayError, OrderGateway};

use super::HttpGateway;

impl OrderGateway for HttpGateway {
    fn list_orders(
        &self,
        page: u32,
        page_size: u32,
        status: Option<OrderStatus>,
    ) -> Result<OrderPage, GatewayError> {
        let filter =
            status.map_or_else(String::new, |status| format!("&status={}", status.as_str()));
        self.get(&format!(
            "/orders?page={page}&page_size={page_size}{filter}"
        ))
    }
}
