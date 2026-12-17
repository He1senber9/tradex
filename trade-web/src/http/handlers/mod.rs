//! HTTP 路由使用的 handler 适配层。
//!
//! handler 只负责提取请求、调用业务服务并生成响应，不直接执行 SQL，也不承担
//! 可复用的业务规则。该模块保持 crate 私有，外部调用方通过 `app()` 使用接口。

pub(crate) mod auth_handler;
pub(crate) mod user_handler;
