//! 数据访问层。
//!
//! 上层依赖 [`UserRepository`] trait 而不是具体 PostgreSQL 类型，使业务逻辑可
//! 通过内存仓储进行快速测试，同时保留生产环境的 SQL 实现。

mod user_repository;

pub use user_repository::{PgUserRepository, RepositoryError, UserRepository, migrate};
