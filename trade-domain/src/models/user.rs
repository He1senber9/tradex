//! 用户数据库实体模型。

use chrono::{DateTime, Utc};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, ToSchema)]
/// 用户数据库实体。
///
/// 该结构不会直接序列化为 HTTP 响应。密码哈希由注册流程单独持久化，不进入
/// 这个公开实体，避免敏感字段意外泄露。
pub struct User {
    /// 用户唯一标识，由服务端生成。
    pub id: Uuid,
    /// 对调用方展示的用户名称。
    pub name: String,
    /// 规范化后的邮箱，以小写形式存储。
    pub email: String,
    /// 用户创建时间，统一使用 UTC。
    pub created_at: DateTime<Utc>,
    /// 用户最近一次更新时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}
