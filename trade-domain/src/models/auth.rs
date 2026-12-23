//! 登录认证相关的领域实体模型。

use chrono::{DateTime, Utc};
use uuid::Uuid;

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
