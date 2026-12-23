//! 领域模型到对外接口契约的请求、响应与分页模型。
//!
//! 所有公开 DTO 与分页查询参数集中在本模块，并通过 `From` 实现与领域实体解耦。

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
