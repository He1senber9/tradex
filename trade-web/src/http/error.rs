//! 应用错误到 HTTP 响应和 OpenAPI 模型的适配。
//!
//! 业务错误本身保持传输层和语言无关；本模块根据请求语言选择展示文案，并负责
//! HTTP 状态码、稳定错误码和脱敏处理。

use std::borrow::Cow;

use axum::{
    Json,
    extract::rejection::{JsonRejection, QueryRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    error::{AppError, ValidationIssue},
    i18n::{Locale, translate_error},
};

#[derive(Debug, Serialize, ToSchema)]
/// 对外稳定的 HTTP 错误响应结构。
pub(crate) struct ErrorBody {
    /// 稳定、适合程序判断的错误码，不随响应语言变化。
    pub(crate) code: &'static str,
    /// 根据 `Accept-Language` 本地化的可读说明。
    pub(crate) message: Cow<'static, str>,
    /// 可选的字段名，仅在字段级校验错误时出现。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) field: Option<&'static str>,
}

/// 同时携带应用错误和请求语言的 HTTP 错误。
#[derive(Debug)]
pub(crate) struct HttpError {
    error: AppError,
    locale: Locale,
}

impl HttpError {
    /// 用指定响应语言包装一个应用错误。
    pub(crate) fn new(error: AppError, locale: Locale) -> Self {
        Self { error, locale }
    }
}

/// 把 Axum JSON 提取器拒绝转换为本地化 HTTP 校验错误。
pub(crate) fn from_json_rejection(rejection: JsonRejection, locale: Locale) -> HttpError {
    tracing::debug!(error = %rejection, "rejected invalid JSON request");
    // 区分缺少 Content-Type、JSON 语法错误和字段结构不匹配，便于调用方定位问题。
    let issue = match rejection {
        JsonRejection::MissingJsonContentType(_) => ValidationIssue::MissingJsonContentType,
        JsonRejection::JsonSyntaxError(_) => ValidationIssue::InvalidJsonSyntax,
        JsonRejection::JsonDataError(_) => ValidationIssue::InvalidJsonData,
        _ => ValidationIssue::InvalidJson,
    };
    HttpError::new(AppError::validation(None, issue), locale)
}

/// 把 Axum 查询参数拒绝转换为本地化 HTTP 校验错误。
pub(crate) fn from_query_rejection(rejection: QueryRejection, locale: Locale) -> HttpError {
    tracing::debug!(error = %rejection, "rejected invalid query parameters");
    HttpError::new(
        AppError::validation(None, ValidationIssue::InvalidQuery),
        locale,
    )
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        // 每个错误变体只在这一处决定状态码和稳定错误码，避免 handler 之间不一致。
        let (status, code, field) = match &self.error {
            AppError::Validation { field, .. } => {
                (StatusCode::UNPROCESSABLE_ENTITY, "VALIDATION_ERROR", *field)
            }
            AppError::Unauthorized => (StatusCode::UNAUTHORIZED, "UNAUTHORIZED", None),
            AppError::InvalidCredentials => (StatusCode::UNAUTHORIZED, "INVALID_CREDENTIALS", None),
            AppError::Forbidden => (StatusCode::FORBIDDEN, "FORBIDDEN", None),
            AppError::UserNotFound => (StatusCode::NOT_FOUND, "USER_NOT_FOUND", None),
            AppError::MarketQuoteNotFound => {
                (StatusCode::NOT_FOUND, "MARKET_QUOTE_NOT_FOUND", None)
            }
            AppError::PositionNotFound => (StatusCode::NOT_FOUND, "POSITION_NOT_FOUND", None),
            AppError::OrderNotFound => (StatusCode::NOT_FOUND, "ORDER_NOT_FOUND", None),
            AppError::StrategyNotFound => (StatusCode::NOT_FOUND, "STRATEGY_NOT_FOUND", None),
            AppError::StrategyTemplateNotFound => {
                (StatusCode::NOT_FOUND, "STRATEGY_TEMPLATE_NOT_FOUND", None)
            }
            AppError::BacktestNotFound => (StatusCode::NOT_FOUND, "BACKTEST_NOT_FOUND", None),
            AppError::Conflict(issue) => {
                let code = match issue {
                    crate::error::ConflictIssue::EmailAlreadyExists => "USER_CONFLICT",
                    crate::error::ConflictIssue::MarketSymbolAlreadyExists => {
                        "MARKET_QUOTE_CONFLICT"
                    }
                    crate::error::ConflictIssue::PositionAlreadyExists => "POSITION_CONFLICT",
                    crate::error::ConflictIssue::StrategyNameAlreadyExists => "STRATEGY_CONFLICT",
                    crate::error::ConflictIssue::StrategyTemplateNameAlreadyExists => {
                        "STRATEGY_TEMPLATE_CONFLICT"
                    }
                };
                (StatusCode::CONFLICT, code, None)
            }
            AppError::ExchangeAccountRejected { .. } => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "EXCHANGE_ACCOUNT_REJECTED",
                None,
            ),
            AppError::ExchangeUnavailable(error) => {
                // 外部行情源细节只进日志，对外统一返回可重试的 502。
                tracing::warn!(error = ?error, "exchange request failed");
                (StatusCode::BAD_GATEWAY, "EXCHANGE_UNAVAILABLE", None)
            }
            AppError::Internal(error) => {
                // 完整错误链只进入受控日志；响应固定使用脱敏文案。
                tracing::error!(error = ?error, "request failed due to an internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", None)
            }
        };

        let message = translate_error(self.locale, &self.error);
        let mut response = (
            status,
            Json(ErrorBody {
                code,
                message,
                field,
            }),
        )
            .into_response();

        if status == StatusCode::UNAUTHORIZED {
            // 告知符合 HTTP 规范的客户端当前资源使用 Bearer 认证方案。
            response
                .headers_mut()
                // 静态合法 Header 值不会失败，因此这里的 unwrap 不依赖用户输入。
                .insert(header::WWW_AUTHENTICATE, "Bearer".parse().unwrap());
        }

        response
    }
}
