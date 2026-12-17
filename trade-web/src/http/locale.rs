//! HTTP 请求语言协商中间件。
//!
//! 中间件解析 `Accept-Language`，将协商结果写入请求扩展，并在响应中写入
//! `Content-Language` 与 `Vary`，供客户端和缓存层正确处理多语言响应。

use axum::{
    extract::{Request, State},
    http::{HeaderValue, header},
    middleware::Next,
    response::Response,
};

use crate::{i18n::Locale, state::AppState};

/// 解析请求语言并将结果注入请求扩展和响应头。
pub(crate) async fn negotiate_locale(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let accept_language = request
        .headers()
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok());
    let locale = Locale::negotiate(accept_language, state.settings().default_locale);

    request.extensions_mut().insert(locale);

    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CONTENT_LANGUAGE,
        HeaderValue::from_static(locale.tag()),
    );
    response
        .headers_mut()
        .append(header::VARY, HeaderValue::from_static("Accept-Language"));
    response
}
