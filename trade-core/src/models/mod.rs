//! 领域模型与 HTTP 数据传输对象。
//!
//! 数据库实体、请求 DTO 和响应 DTO 分属不同结构，防止字段用途混用或意外暴露
//! 内部数据。

pub mod auth;
pub mod backtest;
pub mod binance;
pub mod exchange_account;
pub mod market;
pub mod order;
pub mod position;
pub mod strategy;
pub mod strategy_template;
pub mod user;
