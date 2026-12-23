//! 应用共享状态和 HTTP 运行设置。
//!
//! `AppState` 会被 Axum 克隆并注入每个请求，因此内部必须使用轻量、线程安全且
//! 可廉价复制的字段。当前 `UserService` 内部使用 `Arc<dyn UserRepository>`，
//! 克隆时只增加引用计数。

use std::{sync::Arc, time::Duration};

use axum::http::HeaderValue;

use crate::{
    health::ReadinessCheck,
    i18n::Locale,
    services::{
        AuthService, BacktestService, ExchangeService, MarketQuoteService, OrderService,
        PositionService, StrategyService, StrategyTemplateService, UserService,
    },
};

#[derive(Clone)]
/// HTTP 层运行设置。
pub struct AppSettings {
    // 这些字段只在 crate 内使用，避免外部调用方直接读取共享密钥。
    /// 服务间调用使用的共享 Bearer Token；支持新旧 Token 并存以完成轮换。
    pub(crate) api_tokens: Vec<String>,
    /// 允许访问 API 的浏览器 Origin 白名单。
    pub(crate) cors_allowed_origins: Vec<HeaderValue>,
    /// 单个请求允许执行的最长时间。
    pub(crate) request_timeout: Duration,
    /// 请求体允许占用的最大字节数。
    pub(crate) request_body_limit: usize,
    /// 请求未指定 `Accept-Language` 时使用的默认响应语言。
    pub(crate) default_locale: Locale,
}

impl std::fmt::Debug for AppSettings {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 共享 API Token 不应出现在任何日志或调试输出中。
        formatter
            .debug_struct("AppSettings")
            .field(
                "api_tokens",
                &format_args!("<{} redacted>", self.api_tokens.len()),
            )
            .field("cors_allowed_origins", &self.cors_allowed_origins)
            .field("request_timeout", &self.request_timeout)
            .field("request_body_limit", &self.request_body_limit)
            .field("default_locale", &self.default_locale)
            .finish()
    }
}

impl AppSettings {
    /// 创建一套具有保守默认值的 HTTP 设置。
    ///
    /// 默认不启用 CORS、请求超时为 30 秒、请求体限制为 64 KiB。Token 长度的
    /// 强校验发生在 [`AppState::new`]；默认响应语言为简体中文。
    pub fn new(api_token: impl Into<String>) -> Self {
        Self {
            api_tokens: vec![api_token.into()],
            cors_allowed_origins: Vec::new(),
            request_timeout: Duration::from_secs(30),
            request_body_limit: 64 * 1024,
            default_locale: Locale::DEFAULT,
        }
    }

    /// 替换 API Token 集合，用于灰度轮换多个调用方凭证。
    pub fn with_api_tokens(mut self, tokens: Vec<String>) -> Self {
        self.api_tokens = tokens;
        self
    }

    /// 设置浏览器跨域来源白名单。
    pub fn with_cors_origins(mut self, origins: Vec<HeaderValue>) -> Self {
        self.cors_allowed_origins = origins;
        self
    }

    /// 覆盖单请求超时时间。
    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    /// 覆盖请求体大小限制。
    pub fn with_request_body_limit(mut self, limit: usize) -> Self {
        self.request_body_limit = limit;
        self
    }

    /// 覆盖未提供或无法匹配 `Accept-Language` 时使用的默认语言。
    pub fn with_default_locale(mut self, locale: Locale) -> Self {
        self.default_locale = locale;
        self
    }
}

#[derive(Clone)]
/// 由启动装配层构建的全部业务服务。
///
/// 集中传递业务依赖，避免 [`AppState::new`] 的位置参数随服务数量增长而失控。
pub struct AppServices {
    /// 用户领域业务服务。
    pub user: UserService,
    /// 认证与会话业务服务。
    pub auth: AuthService,
    /// 行情报价业务服务。
    pub market: MarketQuoteService,
    /// 外部交易所行情代理服务。
    pub exchange: ExchangeService,
    /// 持仓业务服务。
    pub position: PositionService,
    /// 委托单业务服务。
    pub order: OrderService,
    /// 策略配置业务服务。
    pub strategy: StrategyService,
    /// 策略模板业务服务。
    pub strategy_template: StrategyTemplateService,
    /// 策略回测业务服务。
    pub backtest: BacktestService,
}

#[derive(Clone)]
/// Axum handler 可访问的共享应用状态。
pub struct AppState {
    /// 用户领域业务服务；HTTP handler 通过该字段调用业务能力。
    pub user_service: UserService,
    /// 认证与会话业务服务。
    pub auth_service: AuthService,
    /// 行情报价业务服务。
    pub market_service: MarketQuoteService,
    /// 外部交易所行情代理服务。
    pub exchange_service: ExchangeService,
    /// 持仓业务服务。
    pub position_service: PositionService,
    /// 委托单业务服务。
    pub order_service: OrderService,
    /// 策略配置业务服务。
    pub strategy_service: StrategyService,
    /// 策略模板业务服务。
    pub strategy_template_service: StrategyTemplateService,
    /// 策略回测业务服务。
    pub backtest_service: BacktestService,
    /// 数据库等外部依赖的就绪检查器。
    readiness: Arc<dyn ReadinessCheck>,
    /// HTTP 设置对 handler 不直接开放，由路由和中间件在 crate 内读取。
    settings: AppSettings,
}

impl AppState {
    /// 组装应用状态并验证共享 Token 的最低安全要求。
    ///
    /// # Panics
    ///
    /// 当 Token 集合为空或任一 Token 少于 32 字符时 panic。该检查用于阻止
    /// 程序化调用方绕过 `Config::from_env` 后使用明显不安全的 Token 启动服务。
    pub fn new(
        services: AppServices,
        readiness: Arc<dyn ReadinessCheck>,
        settings: AppSettings,
    ) -> Self {
        assert!(
            !settings.api_tokens.is_empty()
                && settings.api_tokens.iter().all(|token| token.len() >= 32),
            "API tokens must be non-empty and contain at least 32 characters"
        );
        Self {
            user_service: services.user,
            auth_service: services.auth,
            market_service: services.market,
            exchange_service: services.exchange,
            position_service: services.position,
            order_service: services.order,
            strategy_service: services.strategy,
            strategy_template_service: services.strategy_template,
            backtest_service: services.backtest,
            readiness,
            settings,
        }
    }

    /// 返回当前 HTTP 运行设置。
    ///
    /// 该访问器保持 `pub(crate)`，防止 HTTP 层之外的调用方读取共享密钥。
    pub(crate) fn settings(&self) -> &AppSettings {
        &self.settings
    }

    /// 判断候选 API Token 是否匹配任意一个已配置的 Token。
    ///
    /// 遍历全部 Token 并逐字节比较，避免在匹配时提前退出而泄露列表位置。
    pub(crate) fn accepts_api_token(&self, candidate: &str) -> bool {
        let mut accepted = false;
        // 遍历全部 Token，避免在轮换期间因提前匹配而暴露令牌列表中的位置信息。
        for token in &self.settings.api_tokens {
            accepted |= constant_time_eq(candidate.as_bytes(), token.as_bytes());
        }
        accepted
    }

    /// 执行外部依赖的就绪检查。
    ///
    /// 返回的错误文本仅用于服务端日志，不会直接暴露给探针调用方。
    pub(crate) async fn check_readiness(&self) -> Result<(), String> {
        self.readiness.check().await
    }
}

/// 比较两段字节是否相等，避免在长度相同时因内容差异提前退出。
pub(crate) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }

    left.iter()
        .zip(right)
        .fold(0_u8, |difference, (left, right)| {
            difference | (left ^ right)
        })
        == 0
}

#[cfg(test)]
mod tests {
    use super::AppSettings;

    #[test]
    fn debug_redacts_api_tokens() {
        let settings = AppSettings::new("token-that-must-not-be-logged-123456");

        let rendered = format!("{settings:?}");
        assert!(!rendered.contains("token-that-must-not-be-logged"));
        assert!(rendered.contains("redacted"));
    }
}
