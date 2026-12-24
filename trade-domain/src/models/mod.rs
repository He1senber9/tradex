//! 纯领域模型。
//!
//! 只包含数据库实体、领域枚举与内部聚合数据，不包含 HTTP 请求/响应契约。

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
