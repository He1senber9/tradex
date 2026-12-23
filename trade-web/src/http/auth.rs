//! HTTP Bearer API Token 鉴权中间件。
//!
//! 当前实现面向可信服务间调用。Token 使用固定长度比较，避免验证过程因提前
//! 返回而泄露匹配前缀信息。

use axum::{
    extract::{Request, State},
    http::header,
    middleware::Next,
    response::Response,
};

use uuid::Uuid;

use crate::{error::AppError, http::error::HttpError, i18n::Locale, state::AppState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// 经过鉴权中间件确认的调用方身份。
pub enum AuthPrincipal {
    /// 服务间共享 API Token，可执行管理操作。
    ServiceToken,
    /// 用户会话令牌，只允许访问该用户拥有的资源。
    User(Uuid),
}

impl AuthPrincipal {
    /// 返回会话用户 ID；服务 Token 返回 `None`。
    pub const fn user_id(self) -> Option<Uuid> {
        match self {
            Self::User(id) => Some(id),
            Self::ServiceToken => None,
        }
    }

    /// 要求调用方是服务 Token。
    ///
    /// # Errors
    ///
    /// 用户会话令牌调用管理操作时返回 [`AppError::Forbidden`]。
    pub const fn require_service(self) -> Result<(), AppError> {
        match self {
            Self::ServiceToken => Ok(()),
            Self::User(_) => Err(AppError::Forbidden),
        }
    }

    /// 允许服务 Token 或指定用户本人访问。
    ///
    /// # Errors
    ///
    /// 会话用户访问其他用户资源时返回 [`AppError::Forbidden`]。
    pub fn require_self_or_service(self, user_id: Uuid) -> Result<(), AppError> {
        match self {
            Self::ServiceToken => Ok(()),
            Self::User(current) if current == user_id => Ok(()),
            Self::User(_) => Err(AppError::Forbidden),
        }
    }
}

/// 校验 `Authorization: Bearer <token>`，通过后继续执行后续路由。
///
/// HTTP 认证方案名称按规范进行 ASCII 大小写不敏感比较，Token 本身仍逐字节精确
/// 比较。验证失败不会暴露 Token 是否存在、长度或匹配到第几个字符。
///
/// # Errors
///
/// 当 Authorization 头缺失、不是合法 UTF-8、未使用 Bearer 方案、Token 为空或
/// 与配置值不匹配时返回 401 HTTP 错误。
pub async fn require_api_token(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    let locale = request
        .extensions()
        .get::<Locale>()
        .copied()
        .unwrap_or_default();
    let invalid_token = || HttpError::new(AppError::Unauthorized, locale);

    // 先提取完整认证头；任何格式异常都统一映射为 401，避免向调用方泄露细节。
    let authorization = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(invalid_token)?;
    // 只按第一个空格分隔认证方案与凭证，凭证中其余字符保持原样。
    let (scheme, provided_token) = authorization.split_once(' ').ok_or_else(invalid_token)?;
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return Err(invalid_token());
    }

    // 环境变量复制时可能带入误输入的空白；比较前仅清理 Token 两端空白。
    let provided_token = provided_token.trim().to_owned();
    if provided_token.is_empty() {
        return Err(invalid_token());
    }

    // 静态 API Token 保留给服务间调用；用户会话令牌通过数据库校验。
    if state.accepts_api_token(&provided_token) {
        let mut request = request;
        request.extensions_mut().insert(AuthPrincipal::ServiceToken);
        return Ok(next.run(request).await);
    }

    match state.auth_service.authenticate(&provided_token).await {
        Ok(user_id) => {
            let mut request = request;
            request
                .extensions_mut()
                .insert(AuthPrincipal::User(user_id));
            Ok(next.run(request).await)
        }
        Err(crate::error::AppError::Unauthorized) => Err(invalid_token()),
        Err(error) => Err(HttpError::new(error, locale)),
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::AuthPrincipal;
    use crate::{error::AppError, state::constant_time_eq};

    #[test]
    fn compares_tokens_without_early_exit() {
        // 覆盖相等、同长度不同内容以及不同长度三类核心分支。
        assert!(constant_time_eq(b"same-token", b"same-token"));
        assert!(!constant_time_eq(b"same-token", b"other-token"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn enforces_service_and_self_authorization_rules() {
        let user_id = Uuid::from_u128(11);
        let other_id = Uuid::from_u128(12);

        assert!(AuthPrincipal::ServiceToken.require_service().is_ok());
        assert!(matches!(
            AuthPrincipal::User(user_id).require_service(),
            Err(AppError::Forbidden)
        ));

        assert!(
            AuthPrincipal::ServiceToken
                .require_self_or_service(user_id)
                .is_ok()
        );
        assert!(
            AuthPrincipal::User(user_id)
                .require_self_or_service(user_id)
                .is_ok()
        );
        assert!(matches!(
            AuthPrincipal::User(user_id).require_self_or_service(other_id),
            Err(AppError::Forbidden)
        ));
        assert_eq!(AuthPrincipal::ServiceToken.user_id(), None);
        assert_eq!(AuthPrincipal::User(user_id).user_id(), Some(user_id));
    }
}
