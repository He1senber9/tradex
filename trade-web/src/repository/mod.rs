//! 数据访问层。
//!
//! 上层依赖仓储 trait 而不是具体 PostgreSQL 类型，使业务逻辑可通过内存仓储
//! 进行快速测试，同时保留生产环境的 SQL 实现。

mod market_repository;
mod order_repository;
mod position_repository;
mod user_repository;

pub use market_repository::{MarketQuoteRepository, PgMarketQuoteRepository};
pub use order_repository::{OrderRepository, PgOrderRepository};
pub use position_repository::{PgPositionRepository, PositionRepository};
pub use user_repository::{PgUserRepository, RepositoryError, UserRepository, migrate};
