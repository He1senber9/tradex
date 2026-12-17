//! 桌面客户端访问 `trade-web` 的数据网关层。
//!
//! [`Gateway`] 抽象业务数据访问，使 UI 可以脱离真实 HTTP 实现进行测试。当前
//! 提供阻塞式 `reqwest` 实现，方法运行在 GPUI 后台执行器中。

mod http;

pub use http::HttpGateway;

use thiserror::Error;
use uuid::Uuid;

use trade_core::models::user::{CreateUserRequest, UserPage, UserResponse};

#[derive(Debug, Error)]
/// 网关层向应用层暴露的受控错误集合。
pub enum GatewayError {
    #[error("认证失败，请检查 API Token")]
    /// API Token 缺失、无效或服务端拒绝。
    Unauthorized,

    #[error("{message}（{code}）")]
    /// 服务端返回的业务错误，携带稳定错误码与本地化文案。
    Api {
        /// 服务端返回的稳定错误码。
        code: String,
        /// 服务端返回的本地化文案。
        message: String,
    },

    #[error("网络错误：{0}")]
    /// 连接、超时或反序列化失败。
    Network(String),
}

/// 业务数据访问抽象。
pub trait Gateway: Send + Sync {
    /// 分页查询用户列表。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn list_users(&self, page: u32, page_size: u32) -> Result<UserPage, GatewayError>;

    /// 创建一个新用户并返回服务端保存的记录。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、邮箱冲突或网络失败时返回 [`GatewayError`]。
    fn create_user(&self, request: CreateUserRequest) -> Result<UserResponse, GatewayError>;

    /// 软删除指定用户。
    ///
    /// # Errors
    ///
    /// 认证失败、用户不存在或网络失败时返回 [`GatewayError`]。
    fn delete_user(&self, id: Uuid) -> Result<(), GatewayError>;
}
