//! HTTP 适配层。
//!
//! 本模块集中管理 Axum 路由、Tower 中间件、HTTP 错误响应、健康探针和 API
//! 文档。业务层与仓储层不依赖这里的 HTTP 类型。

use std::time::Duration;

use axum::{
    Router,
    http::{HeaderName, Method, StatusCode, header},
    middleware,
    routing::get,
};
use tower_http::{
    compression::CompressionLayer,
    cors::{AllowOrigin, CorsLayer},
    limit::RequestBodyLimitLayer,
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, RequestId, SetRequestIdLayer},
    timeout::TimeoutLayer,
    trace::TraceLayer,
};

use crate::{
    http::{auth::require_api_token, locale::negotiate_locale},
    i18n::Locale,
    state::AppState,
};

mod auth;
mod docs;
pub(crate) mod error;
pub(crate) mod error_responses;
mod handlers;
mod health;
mod locale;
mod routes;

/// 构建完整的 Axum HTTP 应用。
///
/// 该函数是生产二进制和集成测试共用的稳定入口。它负责：
///
/// 1. 公开 `/api/v1/auth/register` 与只读的交易所行情代理接口，为用户、行情
///    报价和持仓等接口挂载 Bearer API Token 鉴权；
/// 2. 注册存活、就绪检查、OpenAPI 文档和 Swagger UI；
/// 3. 应用请求体限制、压缩、超时和链路追踪中间件；
/// 4. 仅在配置了允许来源时启用 CORS。
///
/// `/health*`、`/openapi.json`、`/docs`、注册接口以及交易所行情代理保持公开，
/// 其余接口必须通过鉴权。
pub fn app(state: AppState) -> Router {
    // `with_state` 会消费状态，因此先复制应用级配置，供外层中间件使用。
    let settings = state.settings().clone();

    // `route_layer` 只保护已经匹配到的用户路由；未匹配的请求仍返回 404。
    let protected = routes::users::router()
        .merge(routes::market::router())
        .merge(routes::positions::router())
        .merge(routes::orders::router())
        .merge(routes::strategy::router())
        .merge(routes::strategy_template::router())
        .merge(routes::backtest::router())
        .merge(routes::auth::protected_router())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_api_token,
        ));
    let api_v1 = routes::auth::router()
        .merge(routes::market::exchange_router())
        .merge(protected);
    let locale_layer = middleware::from_fn_with_state(state.clone(), negotiate_locale);

    let request_id_header = HeaderName::from_static("x-request-id");
    let mut router = Router::new()
        .route("/health", get(health::liveness))
        .route("/health/live", get(health::liveness))
        .route("/health/ready", get(health::readiness))
        .route("/openapi.json", get(docs::openapi_spec))
        .route("/docs", get(docs::swagger_ui))
        // API 版本放在统一前缀中，后续可并行发布 `/api/v2`。
        .nest("/api/v1", api_v1)
        .with_state(state)
        // 以下中间件由外向内包裹请求。请求体限制先于业务提取执行，
        // 防止超大 JSON 被完整读入内存。
        .layer(RequestBodyLimitLayer::new(settings.request_body_limit))
        .layer(CompressionLayer::new())
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            settings.request_timeout,
        ))
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<_>| {
                let request_id = request
                    .extensions()
                    .get::<RequestId>()
                    .and_then(|request_id| request_id.header_value().to_str().ok())
                    .unwrap_or("-");
                let locale = request
                    .extensions()
                    .get::<Locale>()
                    .map_or("-", |locale| locale.tag());
                tracing::info_span!(
                    "http_request",
                    method = %request.method(),
                    uri = %request.uri(),
                    request_id = %request_id,
                    locale = %locale
                )
            }),
        )
        // `Router::layer` 后添加的层位于更外层：先传播响应头，再由最外层生成 ID。
        // 这样生成后的 `x-request-id` 才能被内层 Trace 记录，并复制到最终响应。
        .layer(PropagateRequestIdLayer::new(request_id_header.clone()))
        .layer(SetRequestIdLayer::new(request_id_header, MakeRequestUuid))
        .layer(locale_layer);

    if !settings.cors_allowed_origins.is_empty() {
        // 只声明 API 实际使用的请求头和 HTTP 方法，避免形成过度宽松的 CORS。
        let allowed_headers = [
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            HeaderName::from_static("x-request-id"),
        ];
        let cors = CorsLayer::new()
            .allow_origin(AllowOrigin::list(settings.cors_allowed_origins))
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers(allowed_headers)
            .max_age(Duration::from_secs(600));

        router = router.layer(cors);
    }

    router
}
