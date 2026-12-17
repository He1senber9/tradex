//! 用户实体、请求 DTO、响应 DTO 和分页模型。
//!
//! 所有请求 DTO 都拒绝未知字段。调用方拼错字段或尝试注入未开放字段时会得到
//! `422 Unprocessable Entity`，而不会静默忽略。

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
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

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 用户自助注册接口的请求体。
///
/// 密码不会去除两端空白，必须按调用方提交的原始内容进行哈希。
pub struct RegisterUserRequest {
    /// 原始用户名；进入业务层后会去除首尾空白并校验长度。
    pub name: String,
    /// 原始邮箱；进入业务层后会去除空白并转换为小写。
    pub email: String,
    /// 原始密码；进入业务层后校验长度并使用 Argon2id 哈希。
    pub password: String,
}

impl fmt::Debug for RegisterUserRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RegisterUserRequest")
            .field("name", &self.name)
            .field("email", &self.email)
            .field("password", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 创建用户接口的请求体。
pub struct CreateUserRequest {
    /// 原始用户名；进入业务层后会去除首尾空白并校验长度。
    pub name: String,
    /// 原始邮箱；进入业务层后会去除空白并转换为小写。
    pub email: String,
}

#[derive(Debug, Default, Deserialize, Serialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
/// 局部更新用户接口的请求体。
///
/// 所有字段都是可选的，但业务层要求至少提供一个字段。未提供的字段保持原值。
pub struct UpdateUserRequest {
    /// 新用户名；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 新邮箱；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 返回给 API 调用方的用户数据。
pub struct UserResponse {
    /// 用户唯一标识。
    pub id: Uuid,
    /// 用户名。
    pub name: String,
    /// 规范化后的邮箱。
    pub email: String,
    /// 创建时间。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间。
    pub updated_at: DateTime<Utc>,
}

impl From<&User> for UserResponse {
    fn from(user: &User) -> Self {
        Self {
            id: user.id,
            name: user.name.clone(),
            email: user.email.clone(),
            created_at: user.created_at,
            updated_at: user.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
/// 用户列表分页响应。
pub struct UserPage {
    /// 当前页中的用户。
    pub items: Vec<UserResponse>,
    /// 当前页码，从 1 开始。
    pub page: u32,
    /// 当前页大小。
    pub page_size: u32,
    /// 未删除用户总数。
    pub total: i64,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
/// 用户列表查询参数。
pub struct ListUsersQuery {
    /// 页码，默认值为 1。
    #[param(minimum = 1)]
    pub page: u32,
    /// 每页数量，默认值为 20，最大值为 100。
    #[param(minimum = 1, maximum = 100)]
    pub page_size: u32,
}

impl Default for ListUsersQuery {
    fn default() -> Self {
        // 默认分页限制单次响应大小，避免客户端误请求全量用户数据。
        Self {
            page: 1,
            page_size: 20,
        }
    }
}
