//! 传输层无关的应用错误。
//!
//! 业务层和数据层错误统一转换为 [`AppError`]。HTTP 状态码和 JSON 错误体映射
//! 位于各消费端的传输层，使同一套业务错误可被 API 与桌面客户端复用。

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
/// 可翻译的输入校验问题类型。
pub enum ValidationIssue {
    #[error("page must be at least 1")]
    /// 页码小于 1。
    PageTooSmall,

    #[error("page_size must be between {min} and {max}")]
    /// 页大小不在允许范围内。
    PageSizeOutOfRange {
        /// 允许的最小页大小。
        min: u32,
        /// 允许的最大页大小。
        max: u32,
    },

    #[error("pagination parameters are too large")]
    /// 分页偏移量计算溢出。
    PaginationTooLarge,

    #[error("at least one field must be provided")]
    /// 更新请求没有提供任何字段。
    UpdateEmpty,

    #[error("name must not be empty")]
    /// 用户名称为空。
    NameEmpty,

    #[error("name must not exceed {max} characters")]
    /// 用户名超过最大字符数。
    NameTooLong {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("email format is invalid")]
    /// 邮箱格式不符合要求。
    EmailInvalid,

    #[error("password must contain at least {min} characters")]
    /// 密码长度低于安全下限。
    PasswordTooShort {
        /// 允许的最小字符数。
        min: usize,
    },

    #[error("password must not exceed {max} characters")]
    /// 密码长度超过安全上限。
    PasswordTooLong {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("user id must be a valid UUID")]
    /// 用户 ID 无法解析为 UUID。
    UserIdInvalid,

    #[error("request body is invalid")]
    /// JSON 请求体无法解析或不符合 DTO 结构。
    InvalidJson,

    #[error("query parameters are invalid")]
    /// URL 查询参数无法反序列化。
    InvalidQuery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
/// 可翻译的资源冲突类型。
pub enum ConflictIssue {
    #[error("email already exists")]
    /// 活跃用户邮箱已经存在。
    EmailAlreadyExists,
}

#[derive(Debug, Error)]
/// 可跨 handler、service 和中间件传播的应用错误。
pub enum AppError {
    #[error("validation failed: {issue}")]
    /// 输入格式或业务校验失败，对外映射为 `422`。
    Validation {
        /// 出错字段名；整体请求错误时为 `None`。
        field: Option<&'static str>,
        /// 结构化校验问题，由 HTTP 层按请求语言翻译。
        issue: ValidationIssue,
    },

    #[error("unauthorized")]
    /// 缺少或提供了错误的认证凭证，对外映射为 `401`。
    Unauthorized,

    #[error("user not found")]
    /// 目标用户不存在或已经被软删除，对外映射为 `404`。
    UserNotFound,

    #[error("conflict: {0}")]
    /// 请求与现有资源冲突，例如邮箱重复，对外映射为 `409`。
    Conflict(ConflictIssue),

    #[error("internal server error")]
    /// 不应向客户端暴露细节的内部错误，对外映射为 `500`。
    Internal(#[source] anyhow::Error),
}

impl AppError {
    /// 创建字段级或请求级结构化校验错误。
    pub fn validation(field: impl Into<Option<&'static str>>, issue: ValidationIssue) -> Self {
        Self::Validation {
            field: field.into(),
            issue,
        }
    }

    /// 创建结构化资源冲突错误。
    pub fn conflict(issue: ConflictIssue) -> Self {
        Self::Conflict(issue)
    }

    /// 包装内部错误并保留完整错误链供服务端日志使用。
    pub fn internal(error: impl Into<anyhow::Error>) -> Self {
        Self::Internal(error.into())
    }
}
