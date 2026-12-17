//! 用户领域业务层。
//!
//! 该层不依赖 Axum，也不直接依赖 PostgreSQL；它通过仓储 trait 完成业务操作，
//! 统一处理输入规范化、校验和错误语义。

mod user_service;

pub use user_service::UserService;
