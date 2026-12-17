//! 版本化 API 的路由定义。
//!
//! 路由模块只描述资源路径与 handler 的绑定关系，鉴权和其他公共中间件在 crate
//! 根模块统一挂载。

pub(crate) mod auth;
pub(crate) mod users;
