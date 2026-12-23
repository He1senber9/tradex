//! 用户业务规则和用例。
//!
//! service 是 handler 与 repository 之间的边界：handler 传入 DTO，service 生成
//! 内部实体并调用仓储，最后只返回可公开的响应 DTO。

use std::sync::Arc;

use argon2::{Argon2, password_hash::PasswordHasher};
use chrono::Utc;
use uuid::Uuid;

use crate::{
    error::{AppError, ConflictIssue, ValidationIssue},
    repository::{RepositoryError, UserRepository, UserUpdate},
};
use trade_contract::models::user::{
    CreateUserRequest, ListUsersQuery, RegisterUserRequest, UpdateUserRequest, UserPage,
    UserResponse,
};
use trade_domain::models::user::User;

// 这些限制与 OpenAPI 契约及数据库约束保持一致。
const MAX_NAME_LENGTH: usize = 100;
const MAX_EMAIL_LENGTH: usize = 254;
const MAX_PAGE_SIZE: u32 = 100;
const MIN_PASSWORD_LENGTH: usize = 8;
const MAX_PASSWORD_LENGTH: usize = 128;

#[derive(Clone)]
/// 用户领域服务。
///
/// 内部通过 `Arc<dyn UserRepository>` 共享仓储，因此克隆 service 时不会复制数据库
/// 连接或业务状态。
pub struct UserService {
    repository: Arc<dyn UserRepository>,
}

impl UserService {
    /// 使用指定仓储创建用户服务。
    pub fn new(repository: Arc<dyn UserRepository>) -> Self {
        Self { repository }
    }

    /// 校验分页参数并查询一页活跃用户。
    ///
    /// # Errors
    ///
    /// 页码为 0、页大小超出 `1..=100`、偏移量溢出或仓储查询失败时返回
    /// [`AppError`]。
    pub async fn list(&self, query: ListUsersQuery) -> Result<UserPage, AppError> {
        // 明确拒绝 0，而不是静默修正，便于客户端发现分页参数错误。
        if query.page == 0 {
            return Err(AppError::validation("page", ValidationIssue::PageTooSmall));
        }
        if !(1..=MAX_PAGE_SIZE).contains(&query.page_size) {
            return Err(AppError::validation(
                "page_size",
                ValidationIssue::PageSizeOutOfRange {
                    min: 1,
                    max: MAX_PAGE_SIZE,
                },
            ));
        }

        // 使用 checked_mul 防止极端页码导致整数溢出。
        let offset = (query.page - 1)
            .checked_mul(query.page_size)
            .ok_or_else(|| AppError::validation("page", ValidationIssue::PaginationTooLarge))?;
        let (users, total) = self
            .repository
            .list(i64::from(query.page_size), i64::from(offset))
            .await
            .map_err(map_repository_error)?;

        Ok(UserPage {
            // 实体只在本层转换为公开 DTO，响应不会包含数据库专属字段。
            items: users.iter().map(UserResponse::from).collect(),
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    /// 查询单个未删除用户。
    ///
    /// # Errors
    ///
    /// 用户不存在或已软删除时返回 [`AppError::UserNotFound`]；仓储查询失败时
    /// 返回内部错误。
    pub async fn get(&self, id: Uuid) -> Result<UserResponse, AppError> {
        let user = self
            .repository
            .find_by_id(id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::UserNotFound)?;

        Ok(UserResponse::from(&user))
    }

    /// 规范化输入并创建用户。
    ///
    /// # Errors
    ///
    /// 名称或邮箱不合法时返回校验错误；邮箱重复时返回冲突错误；持久化失败时
    /// 返回内部错误。
    pub async fn create(&self, request: CreateUserRequest) -> Result<UserResponse, AppError> {
        // 创建时间与更新时间在首次插入时相同，统一使用服务端 UTC 时间。
        let now = Utc::now();
        let user = User {
            id: Uuid::new_v4(),
            name: normalize_name(&request.name)?,
            email: normalize_email(&request.email)?,
            created_at: now,
            updated_at: now,
        };

        self.repository
            .create(user)
            .await
            .map(|user| UserResponse::from(&user))
            .map_err(map_repository_error)
    }

    /// 校验注册信息、哈希密码并创建可登录用户。
    ///
    /// 密码不会进行 trim，Argon2id 哈希在阻塞线程池中计算，避免阻塞异步运行时。
    ///
    /// # Errors
    ///
    /// 名称、邮箱或密码不合法时返回校验错误；邮箱重复时返回冲突错误；密码哈希
    /// 或持久化失败时返回内部错误。
    pub async fn register(&self, request: RegisterUserRequest) -> Result<UserResponse, AppError> {
        let name = normalize_name(&request.name)?;
        let email = normalize_email(&request.email)?;
        validate_password(&request.password)?;
        let password_hash = hash_password(request.password).await?;

        let now = Utc::now();
        let user = User {
            id: Uuid::new_v4(),
            name,
            email,
            created_at: now,
            updated_at: now,
        };

        self.repository
            .create_registered(user, password_hash)
            .await
            .map(|user| UserResponse::from(&user))
            .map_err(map_repository_error)
    }

    /// 规范化输入并局部更新用户。
    ///
    /// # Errors
    ///
    /// 请求没有提供任何字段、字段格式非法、邮箱重复或用户不存在时返回
    /// [`AppError`]。
    pub async fn update(
        &self,
        id: Uuid,
        request: UpdateUserRequest,
    ) -> Result<UserResponse, AppError> {
        // 空 PATCH 没有业务意义，明确拒绝可以避免一次无效数据库写操作。
        if request.name.is_none() && request.email.is_none() {
            return Err(AppError::validation(None, ValidationIssue::UpdateEmpty));
        }

        let name = request.name.as_deref().map(normalize_name).transpose()?;
        let email = request.email.as_deref().map(normalize_email).transpose()?;
        let user = self
            .repository
            .update(id, UserUpdate { name, email })
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::UserNotFound)?;

        Ok(UserResponse::from(&user))
    }

    /// 软删除指定用户。
    ///
    /// # Errors
    ///
    /// 用户不存在或已删除时返回 [`AppError::UserNotFound`]；仓储操作失败时返回
    /// 内部错误。
    pub async fn delete(&self, id: Uuid) -> Result<(), AppError> {
        if self
            .repository
            .delete(id)
            .await
            .map_err(map_repository_error)?
        {
            Ok(())
        } else {
            Err(AppError::UserNotFound)
        }
    }
}

/// 清理用户名两端空白并检查非空与字符数上限。
fn normalize_name(name: &str) -> Result<String, AppError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::validation("name", ValidationIssue::NameEmpty));
    }
    if name.chars().count() > MAX_NAME_LENGTH {
        return Err(AppError::validation(
            "name",
            ValidationIssue::NameTooLong {
                max: MAX_NAME_LENGTH,
            },
        ));
    }
    Ok(name.to_owned())
}

/// 规范化邮箱并执行与 OpenAPI/数据库一致的基础格式校验。
fn normalize_email(email: &str) -> Result<String, AppError> {
    // 邮箱统一转小写，配合数据库大小写不敏感唯一索引避免重复账户。
    let email = email.trim().to_lowercase();
    if email.is_empty() || email.len() > MAX_EMAIL_LENGTH {
        return Err(AppError::validation("email", ValidationIssue::EmailInvalid));
    }

    // 只接受一个 `@`，并要求域名包含点号，符合外部 API 的保守输入要求。
    let Some((local, domain)) = email.split_once('@') else {
        return Err(AppError::validation("email", ValidationIssue::EmailInvalid));
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || email.chars().any(char::is_whitespace)
        || !domain.contains('.')
    {
        return Err(AppError::validation("email", ValidationIssue::EmailInvalid));
    }

    Ok(email)
}

/// 校验密码字符数；密码内容本身不做 trim 或其他规范化。
fn validate_password(password: &str) -> Result<(), AppError> {
    let length = password.chars().count();
    if length < MIN_PASSWORD_LENGTH {
        return Err(AppError::validation(
            "password",
            ValidationIssue::PasswordTooShort {
                min: MIN_PASSWORD_LENGTH,
            },
        ));
    }
    if length > MAX_PASSWORD_LENGTH {
        return Err(AppError::validation(
            "password",
            ValidationIssue::PasswordTooLong {
                max: MAX_PASSWORD_LENGTH,
            },
        ));
    }
    Ok(())
}

/// 在阻塞线程池中生成带随机盐的 Argon2id PHC 哈希。
async fn hash_password(password: String) -> Result<String, AppError> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
    })
    .await
    .map_err(|error| AppError::internal(anyhow::Error::new(error)))?
    .map_err(|error| AppError::internal(anyhow::Error::new(error)))
}

/// 把仓储错误转换为不泄露数据库细节的业务错误。
fn map_repository_error(error: RepositoryError) -> AppError {
    match error {
        RepositoryError::Conflict => AppError::conflict(ConflictIssue::EmailAlreadyExists),
        RepositoryError::Database(error) => AppError::internal(error),
    }
}

#[cfg(test)]
mod tests {
    use argon2::{Argon2, password_hash::PasswordVerifier};

    use super::{hash_password, normalize_email, normalize_name, validate_password};

    #[test]
    fn normalizes_user_input() {
        // 验证首尾空白清理与邮箱大小写规范化。
        assert_eq!(normalize_name("  Alice  ").unwrap(), "Alice");
        assert_eq!(
            normalize_email("  Alice@Example.COM ").unwrap(),
            "alice@example.com"
        );
    }

    #[test]
    fn rejects_invalid_user_input() {
        // 验证空名称、缺失域名和非单 `@` 输入会被拒绝。
        assert!(normalize_name("   ").is_err());
        assert!(normalize_email("not-an-email").is_err());
        assert!(normalize_email("two@@example.com").is_err());
    }

    #[test]
    fn validates_password_length_without_trimming() {
        assert!(validate_password("1234567").is_err());
        assert!(validate_password(" 1234567").is_ok());
        assert!(validate_password(&"a".repeat(128)).is_ok());
        assert!(validate_password(&"a".repeat(129)).is_err());
    }

    #[tokio::test]
    async fn hashes_passwords_with_argon2id() {
        let password = "correct horse battery staple";
        let hash = hash_password(password.to_owned())
            .await
            .expect("password should hash");

        assert!(hash.starts_with("$argon2id$"));
        assert!(
            Argon2::default()
                .verify_password(password.as_bytes(), hash.as_str())
                .is_ok()
        );
    }
}
