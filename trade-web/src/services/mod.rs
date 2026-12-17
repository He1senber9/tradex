//! 业务层。
//!
//! 该层不依赖 Axum，也不直接依赖 PostgreSQL；它通过仓储 trait 完成业务操作，
//! 统一处理输入规范化、校验和错误语义。

mod auth_service;
mod market_service;
mod order_service;
mod position_service;
mod user_service;

pub use auth_service::AuthService;
pub use market_service::MarketQuoteService;
pub use order_service::OrderService;
pub use position_service::PositionService;
pub use user_service::UserService;
