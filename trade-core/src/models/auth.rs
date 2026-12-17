//! 登录认证相关的请求、响应与会话实体模型。

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::models::user::UserResponse;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 邮箱密码登录接口的请求体。
///
/// 密码不会去除两端空白，必须按调用方提交的原始内容参与验证。
pub struct LoginRequest {
    /// 登录邮箱；进入业务层后会去除空白并转换为小写。
    pub email: String,
    /// 登录密码。
    pub password: String,
}

impl fmt::Debug for LoginRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LoginRequest")
            .field("email", &self.email)
            .field("password", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 登录成功后返回的会话令牌与用户信息。
pub struct LoginResponse {
    /// 不透明访问令牌；客户端使用 `Authorization: Bearer <token>` 访问受保护接口。
    pub token: String,
    /// 令牌过期时间，统一使用 UTC。
    pub expires_at: DateTime<Utc>,
    /// 登录用户公开信息。
    pub user: UserResponse,
}

#[derive(Debug, Clone)]
/// 用户会话数据库实体。
///
/// 数据库只保存令牌 SHA-256 哈希，不保存明文令牌。
pub struct UserSession {
    /// 会话唯一标识，由服务端生成。
    pub id: Uuid,
    /// 所属用户 ID。
    pub user_id: Uuid,
    /// 令牌的 SHA-256 十六进制哈希。
    pub token_hash: String,
    /// 会话过期时间，统一使用 UTC。
    pub expires_at: DateTime<Utc>,
    /// 创建时间，统一使用 UTC。
    pub created_at: DateTime<Utc>,
}
