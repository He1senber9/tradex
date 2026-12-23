//! 邮箱密码登录与会话令牌业务规则。

use std::sync::Arc;

use argon2::{Argon2, password_hash::PasswordVerifier};
use chrono::{Duration, Utc};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    error::AppError,
    repository::{RepositoryError, UserRepository},
};
use trade_contract::models::{
    auth::{LoginRequest, LoginResponse},
    user::UserResponse,
};
use trade_domain::models::auth::UserSession;

const SESSION_TTL_HOURS: i64 = 24;

#[derive(Clone)]
/// 认证领域服务。
pub struct AuthService {
    repository: Arc<dyn UserRepository>,
}

impl AuthService {
    /// 使用指定用户仓储创建认证服务。
    pub fn new(repository: Arc<dyn UserRepository>) -> Self {
        Self { repository }
    }

    /// 校验邮箱密码并签发不透明会话令牌。
    ///
    /// # Errors
    ///
    /// 邮箱或密码不匹配时返回 [`AppError::InvalidCredentials`]；哈希校验或仓储
    /// 操作失败时返回内部错误。
    pub async fn login(&self, request: LoginRequest) -> Result<LoginResponse, AppError> {
        let email = request.email.trim().to_lowercase();
        if email.is_empty() || request.password.is_empty() {
            return Err(AppError::InvalidCredentials);
        }

        let Some((user, password_hash)) = self
            .repository
            .find_credentials_by_email(email)
            .await
            .map_err(map_repository_error)?
        else {
            return Err(AppError::InvalidCredentials);
        };

        let password = request.password;
        let verified = tokio::task::spawn_blocking(move || {
            Argon2::default()
                .verify_password(password.as_bytes(), password_hash.as_str())
                .is_ok()
        })
        .await
        .map_err(|error| AppError::internal(anyhow::Error::new(error)))?;
        if !verified {
            return Err(AppError::InvalidCredentials);
        }

        let token = generate_token();
        let now = Utc::now();
        let expires_at = now + Duration::hours(SESSION_TTL_HOURS);
        let session = UserSession {
            id: Uuid::new_v4(),
            user_id: user.id,
            token_hash: hash_token(&token),
            expires_at,
            created_at: now,
        };
        self.repository
            .create_session(session)
            .await
            .map_err(map_repository_error)?;

        Ok(LoginResponse {
            token,
            expires_at,
            user: UserResponse::from(&user),
        })
    }

    /// 校验会话令牌并返回对应用户 ID。
    ///
    /// # Errors
    ///
    /// 令牌不存在、已过期或已撤销时返回 [`AppError::Unauthorized`]；仓储查询失败
    /// 时返回内部错误。
    pub async fn authenticate(&self, token: &str) -> Result<Uuid, AppError> {
        self.repository
            .find_active_session_user(hash_token(token), Utc::now())
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::Unauthorized)
    }

    /// 撤销指定会话令牌；令牌不存在时保持幂等成功。
    ///
    /// # Errors
    ///
    /// 仓储写入失败时返回内部错误。
    pub async fn logout(&self, token: &str) -> Result<(), AppError> {
        self.repository
            .revoke_session(hash_token(token))
            .await
            .map_err(map_repository_error)?;
        Ok(())
    }
}

/// 生成高熵不透明令牌，返回 64 位十六进制字符串。
fn generate_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// 计算令牌的 SHA-256 十六进制哈希。
fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn map_repository_error(error: RepositoryError) -> AppError {
    AppError::internal(error)
}

#[cfg(test)]
mod tests {
    use super::{generate_token, hash_token};

    #[test]
    fn generates_long_random_tokens_and_stable_hashes() {
        let first = generate_token();
        let second = generate_token();
        assert_eq!(first.len(), 64);
        assert_ne!(first, second);
        assert_eq!(hash_token(&first).len(), 64);
        assert_eq!(hash_token(&first), hash_token(&first));
    }
}
