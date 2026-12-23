#![deny(missing_docs)]
#![warn(clippy::missing_errors_doc)]
#![warn(clippy::missing_panics_doc)]
//! `trade-contract` 的对外接口契约层。
//!
//! 本 crate 承载 HTTP 请求/响应 DTO、分页模型、OpenAPI 契约与错误文案国际化，
//! 仅依赖 `trade-domain` 的领域模型和错误类型，不依赖传输或存储实现。

pub mod i18n;
pub mod models;
