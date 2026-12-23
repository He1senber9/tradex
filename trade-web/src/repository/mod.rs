//! 数据访问层。
//!
//! 上层依赖仓储 trait 而不是具体 PostgreSQL 类型，使业务逻辑可通过内存仓储
//! 进行快速测试，同时保留生产环境的 SQL 实现。

pub(crate) mod backtest_repository;
pub(crate) mod exchange_proxy_repository;
mod market_repository;
mod order_repository;
mod position_repository;
pub(crate) mod profit_history_repository;
pub(crate) mod resource_repository;
mod strategy_repository;
mod strategy_template_repository;
mod user_repository;

pub(crate) use exchange_proxy_repository::{ExchangeProxyRepository, PgExchangeProxyRepository};
pub use market_repository::{MarketQuoteRepository, MarketQuoteUpdate, PgMarketQuoteRepository};
pub use order_repository::{OrderRepository, OrderStatusUpdate, PgOrderRepository};
pub use position_repository::{PgPositionRepository, PositionRepository, PositionUpdate};
pub use strategy_repository::{PgStrategyRepository, StrategyRepository, StrategyUpdate};
pub use strategy_template_repository::{
    PgStrategyTemplateRepository, StrategyTemplateRepository, StrategyTemplateUpdate,
};
pub use user_repository::{PgUserRepository, RepositoryError, UserRepository, UserUpdate, migrate};
