//! OpenAPI 文档与 Swagger UI 路由。
//!
//! OpenAPI 由 DTO 和 handler 上的 `utoipa` 注解编译生成。接口字段、参数或响应
//! 变化时会同步反映到规范中，避免手工 JSON 与实现漂移。文档路由保持公开，便于
//! 客户端在获取 API Token 前了解认证方式。

use axum::{Json, response::Html};
use utoipa::{
    Modify, OpenApi,
    openapi::{
        OpenApi as OpenApiDocument,
        security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
    },
};

use crate::{
    http::{
        error::ErrorBody,
        handlers::{
            auth_handler::{__path_login, __path_logout, __path_register_user},
            market_handler::{
                __path_create_market_quote, __path_delete_market_quote, __path_get_market_quote,
                __path_list_market_quotes, __path_update_market_quote,
            },
            order_handler::{
                __path_create_order, __path_delete_order, __path_get_order, __path_list_orders,
                __path_update_order,
            },
            position_handler::{
                __path_create_position, __path_delete_position, __path_get_position,
                __path_list_positions, __path_update_position,
            },
            user_handler::{
                __path_create_user, __path_delete_user, __path_get_user_by_id, __path_list_users,
                __path_update_user,
            },
        },
    },
    models::{
        auth::{LoginRequest, LoginResponse},
        market::{
            CreateMarketQuoteRequest, MarketQuotePage, MarketQuoteResponse,
            UpdateMarketQuoteRequest,
        },
        order::{CreateOrderRequest, OrderPage, OrderResponse, UpdateOrderRequest},
        position::{CreatePositionRequest, PositionPage, PositionResponse, UpdatePositionRequest},
        user::{CreateUserRequest, RegisterUserRequest, UpdateUserRequest, UserPage, UserResponse},
    },
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Trade Web User API",
        version = "1.0.0",
        description = "Versioned user resource API using Bearer API tokens. Error messages are localized using the Accept-Language header (zh-CN, en-US)."
    ),
    servers(
        (url = "/api/v1", description = "Versioned API root")
    ),
    paths(
        register_user,
        login,
        logout,
        list_users,
        create_user,
        get_user_by_id,
        update_user,
        delete_user,
        list_market_quotes,
        create_market_quote,
        get_market_quote,
        update_market_quote,
        delete_market_quote,
        list_positions,
        create_position,
        get_position,
        update_position,
        delete_position,
        list_orders,
        create_order,
        get_order,
        update_order,
        delete_order
    ),
    components(schemas(
        RegisterUserRequest,
        LoginRequest,
        LoginResponse,
        CreateUserRequest,
        UpdateUserRequest,
        UserResponse,
        UserPage,
        CreateMarketQuoteRequest,
        UpdateMarketQuoteRequest,
        MarketQuoteResponse,
        MarketQuotePage,
        CreatePositionRequest,
        UpdatePositionRequest,
        PositionResponse,
        PositionPage,
        CreateOrderRequest,
        UpdateOrderRequest,
        OrderResponse,
        OrderPage,
        ErrorBody
    )),
    modifiers(&SecurityAddon)
)]
struct ApiDoc;

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut OpenApiDocument) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("opaque")
                        .build(),
                ),
            );
        }
    }
}

/// 返回由代码生成的最新 OpenAPI 3.1 规范。
pub async fn openapi_spec() -> Json<OpenApiDocument> {
    Json(ApiDoc::openapi())
}

/// 返回加载 `/openapi.json` 的 Swagger UI 页面。
///
/// 页面资源通过 CDN 加载，生产环境若不允许外部脚本，应改为自托管静态资源或
/// CSP 白名单。
pub async fn swagger_ui() -> Html<&'static str> {
    Html(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Trade Web API Docs</title>
  <link rel="stylesheet" href="https://unpkg.com/swagger-ui-dist@5/swagger-ui.css">
</head>
<body>
  <div id="swagger-ui"></div>
  <script src="https://unpkg.com/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
  <script>
    SwaggerUIBundle({ url: '/openapi.json', dom_id: '#swagger-ui' });
  </script>
</body>
</html>"#,
    )
}
