#![deny(missing_docs)]
#![warn(clippy::missing_errors_doc)]
#![warn(clippy::missing_panics_doc)]
//! `trade-web` 的公开库入口。
//!
//! 本 crate 采用适合当前规模的模块化单体结构：
//!
//! - [`bootstrap`]：API 与未来 Worker 共用的日志、数据库、迁移和退出信号；
//! - [`runtime`]：不同进程运行模式，当前提供 HTTP API；
//! - [`http`]：Axum 路由、Tower 中间件、健康探针、文档和 HTTP 错误映射；
//! - [`services`]：输入规范化、业务校验和用例编排；
//! - [`repository`]：数据访问抽象与 PostgreSQL 实现；
//! - [`config`]、[`state`]、[`health`]：共享配置、状态和健康检查能力。
//!
//! 领域模型、应用错误和国际化文案位于 `trade-core`，本 crate 以
//! [`models`]、[`error`]、[`i18n`] 重新导出，保持对既有调用方和集成测试的兼容。
//!
//! 生产二进制和集成测试共用 [`app`]，避免路由和中间件装配出现两套行为。

pub mod bootstrap;
pub mod config;
pub mod health;
pub mod http;
pub mod repository;
pub mod runtime;
pub mod services;
pub mod state;

pub use bootstrap::postgres_state;
pub use http::app;
pub use trade_core::{error, i18n, models};
