//! 网关层统一错误类型。

use thiserror::Error;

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
