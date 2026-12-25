//! 委托单只读查询网关实现。

use trade_contract::models::order::OrderPage;

use crate::gateway::{GatewayError, OrderGateway};

use super::HttpGateway;

impl OrderGateway for HttpGateway {
    fn list_orders(&self, page: u32, page_size: u32) -> Result<OrderPage, GatewayError> {
        self.get(&format!("/orders?page={page}&page_size={page_size}"))
    }
}
