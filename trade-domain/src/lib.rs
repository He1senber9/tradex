#![deny(missing_docs)]
#![warn(clippy::missing_errors_doc)]
#![warn(clippy::missing_panics_doc)]
//! `trade-domain` 的纯领域层。
//!
//! 本 crate 只包含数据库实体、领域枚举、内部收益事件模型与应用错误，不依赖
//! 任何 HTTP、Axum、SQLx 或 PostgreSQL 实现：
//!
//! - [`models`]：领域实体与值对象；
//! - [`error`]：传输层无关的应用错误，HTTP 状态码映射由消费端负责。

pub mod error;
pub mod models;
