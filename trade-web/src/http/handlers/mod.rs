//! HTTP handler 模块集合。
//!
//! 每个 handler 负责参数提取、调用业务服务并把结果映射为 HTTP 响应。

pub(crate) mod auth_handler;
pub(crate) mod backtest_handler;
pub(crate) mod market_handler;
pub(crate) mod order_handler;
pub(crate) mod position_handler;
pub(crate) mod strategy_handler;
pub(crate) mod strategy_template_handler;
pub(crate) mod user_handler;
