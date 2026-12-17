//! 表现层：gpui-kit 视图。
//!
//! 视图只负责渲染与交互，不直接访问 HTTP；数据通过 [`crate::gateway::Gateway`]
//! 抽象获取。

pub mod user;
