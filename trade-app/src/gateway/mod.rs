//! 桌面客户端访问 `trade-web` 的数据网关层。
//!
//! 领域接口按业务拆分在 [`traits`] 中，UI 面板只依赖自己需要的接口；[`HttpGateway`]
//! 提供阻塞式 `reqwest` 实现，方法运行在 GPUI 后台执行器中。

mod error;
mod http;
mod traits;

pub use error::GatewayError;
pub use http::HttpGateway;
pub use traits::{
    AuthGateway, BacktestGateway, ExchangeAccountGateway, Gateway, MarketGateway, OrderGateway,
    PositionGateway, StrategyGateway, StrategyTemplateGateway,
};

use std::sync::Arc;

/// 构建不带 Token 的公开行情网关；服务地址非法时返回 `None`。
pub fn public_market_gateway(base_url: &str) -> Option<Arc<dyn MarketGateway>> {
    HttpGateway::new(base_url.to_owned(), String::new())
        .ok()
        .map(|gateway| Arc::new(gateway) as Arc<dyn MarketGateway>)
}
