#![deny(missing_docs)]
#![warn(clippy::missing_errors_doc)]
#![warn(clippy::missing_panics_doc)]
//! `trade-core` 的共享领域层。
//!
//! 本 crate 只包含 `trade-web` 与未来 `trade-app` 等消费端复用的纯领域内容，
//! 不依赖任何传输层（Axum、HTTP）或存储层（SQLx、PostgreSQL）：
//!
//! - [`models`]：数据库实体与 HTTP DTO，字段用途分明、不泄露内部数据；
//! - [`error`]：传输层无关的应用错误，HTTP 状态码映射由消费端负责；
//! - [`i18n`]：响应语言协商与错误文案翻译。

pub mod error;
pub mod i18n;
pub mod models;
