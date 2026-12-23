//! 业务层。
//!
//! 该层不依赖 Axum，也不直接依赖 PostgreSQL；它通过仓储 trait 完成业务操作，
//! 统一处理输入规范化、校验和错误语义。

mod auth_service;
mod backtest_service;
mod exchange;
mod market_service;
mod order_service;
mod position_service;
mod strategy_service;
mod strategy_template_service;
mod strategy_validation;
mod user_service;
mod validation;

pub use auth_service::AuthService;
pub use backtest_service::BacktestService;
pub(crate) use exchange::{BinanceExchangeOptions, DEFAULT_EXCHANGE_PROXY_URL, ExchangeProxyState};
pub use exchange::{
    ExchangeAccountSource, ExchangeLatencyProbe, ExchangeMarketSource, ExchangeService,
    ProfitHistoryOwner,
};
pub use market_service::MarketQuoteService;
pub use order_service::OrderService;
pub use position_service::PositionService;
pub use strategy_service::StrategyService;
pub use strategy_template_service::StrategyTemplateService;
pub use user_service::UserService;
