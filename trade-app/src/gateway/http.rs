//! 基于 `reqwest` 阻塞客户端的网关实现。
//!
//! 阻塞调用被包裹在 GPUI 后台执行器中，避免阻塞 UI 线程。所有请求统一附加
//! `Authorization: Bearer` 头，并把非成功响应映射为 [`GatewayError`]。

use std::time::Duration;

use serde_json::Value;
use uuid::Uuid;

use trade_core::models::{
    auth::{LoginRequest, LoginResponse},
    market::{
        CreateMarketQuoteRequest, MarketQuotePage, MarketQuoteResponse, UpdateMarketQuoteRequest,
    },
    order::{CreateOrderRequest, OrderPage, OrderResponse, OrderStatus, UpdateOrderRequest},
    position::{CreatePositionRequest, PositionPage, PositionResponse, UpdatePositionRequest},
    user::{CreateUserRequest, UpdateUserRequest, UserPage, UserResponse},
};

use super::{Gateway, GatewayError};

#[derive(Debug, Clone)]
/// 面向 `trade-web` HTTP API 的网关实现。
pub struct HttpGateway {
    base_url: String,
    token: String,
    client: reqwest::blocking::Client,
}

impl HttpGateway {
    /// 创建网关并校验服务地址合法性。
    ///
    /// # Errors
    ///
    /// HTTP 客户端构造失败时返回 [`GatewayError::Network`]。
    pub fn new(base_url: String, token: String) -> Result<Self, GatewayError> {
        let base_url = base_url.trim().trim_end_matches('/').to_owned();
        let has_scheme = base_url.starts_with("http://") || base_url.starts_with("https://");
        let has_host = base_url
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty());
        if !has_scheme || !has_host {
            return Err(GatewayError::Network(
                "服务地址必须以 http:// 或 https:// 开头".to_owned(),
            ));
        }

        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|error| GatewayError::Network(error.to_string()))?;

        Ok(Self {
            base_url,
            token,
            client,
        })
    }

    /// 解析服务端错误响应为稳定的网关错误。
    fn error_from(response: reqwest::blocking::Response) -> GatewayError {
        let body = response.text().unwrap_or_default();

        let (code, message) = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|value| {
                let code = value.get("code")?.as_str()?.to_owned();
                let message = value.get("message")?.as_str()?.to_owned();
                Some((code, message))
            })
            .unwrap_or_else(|| ("HTTP_ERROR".to_owned(), body));

        GatewayError::Api { code, message }
    }

    /// 发送请求并映射非成功响应。
    fn check(
        response: reqwest::blocking::Response,
        success: u16,
    ) -> Result<reqwest::blocking::Response, GatewayError> {
        let status = response.status().as_u16();
        if status == 401 {
            return Err(GatewayError::Unauthorized);
        }
        if status != success {
            return Err(Self::error_from(response));
        }
        Ok(response)
    }
}

impl Gateway for HttpGateway {
    fn list_users(&self, page: u32, page_size: u32) -> Result<UserPage, GatewayError> {
        let url = format!(
            "{}/api/v1/users?page={page}&page_size={page_size}",
            self.base_url
        );
        let response = self
            .client
            .get(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 200)?
            .json::<UserPage>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn create_user(&self, request: CreateUserRequest) -> Result<UserResponse, GatewayError> {
        let url = format!("{}/api/v1/users", self.base_url);
        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.token)
            .json(&request)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 201)?
            .json::<UserResponse>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn update_user(
        &self,
        id: Uuid,
        request: UpdateUserRequest,
    ) -> Result<UserResponse, GatewayError> {
        let url = format!("{}/api/v1/users/{id}", self.base_url);
        let response = self
            .client
            .patch(&url)
            .bearer_auth(&self.token)
            .json(&request)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 200)?
            .json::<UserResponse>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn delete_user(&self, id: Uuid) -> Result<(), GatewayError> {
        let url = format!("{}/api/v1/users/{id}", self.base_url);
        let response = self
            .client
            .delete(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 204)?;
        Ok(())
    }

    fn list_market_quotes(
        &self,
        page: u32,
        page_size: u32,
    ) -> Result<MarketQuotePage, GatewayError> {
        let url = format!(
            "{}/api/v1/market/quotes?page={page}&page_size={page_size}",
            self.base_url
        );
        let response = self
            .client
            .get(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 200)?
            .json::<MarketQuotePage>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn create_market_quote(
        &self,
        request: CreateMarketQuoteRequest,
    ) -> Result<MarketQuoteResponse, GatewayError> {
        let url = format!("{}/api/v1/market/quotes", self.base_url);
        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.token)
            .json(&request)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 201)?
            .json::<MarketQuoteResponse>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn update_market_quote(
        &self,
        id: Uuid,
        request: UpdateMarketQuoteRequest,
    ) -> Result<MarketQuoteResponse, GatewayError> {
        let url = format!("{}/api/v1/market/quotes/{id}", self.base_url);
        let response = self
            .client
            .patch(&url)
            .bearer_auth(&self.token)
            .json(&request)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 200)?
            .json::<MarketQuoteResponse>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn delete_market_quote(&self, id: Uuid) -> Result<(), GatewayError> {
        let url = format!("{}/api/v1/market/quotes/{id}", self.base_url);
        let response = self
            .client
            .delete(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 204)?;
        Ok(())
    }

    fn list_positions(
        &self,
        page: u32,
        page_size: u32,
        user_id: Option<Uuid>,
    ) -> Result<PositionPage, GatewayError> {
        let filter = user_id.map_or_else(String::new, |id| format!("&user_id={id}"));
        let url = format!(
            "{}/api/v1/positions?page={page}&page_size={page_size}{filter}",
            self.base_url
        );
        let response = self
            .client
            .get(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 200)?
            .json::<PositionPage>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn create_position(
        &self,
        request: CreatePositionRequest,
    ) -> Result<PositionResponse, GatewayError> {
        let url = format!("{}/api/v1/positions", self.base_url);
        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.token)
            .json(&request)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 201)?
            .json::<PositionResponse>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn update_position(
        &self,
        id: Uuid,
        request: UpdatePositionRequest,
    ) -> Result<PositionResponse, GatewayError> {
        let url = format!("{}/api/v1/positions/{id}", self.base_url);
        let response = self
            .client
            .patch(&url)
            .bearer_auth(&self.token)
            .json(&request)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 200)?
            .json::<PositionResponse>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn delete_position(&self, id: Uuid) -> Result<(), GatewayError> {
        let url = format!("{}/api/v1/positions/{id}", self.base_url);
        let response = self
            .client
            .delete(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 204)?;
        Ok(())
    }

    fn list_orders(
        &self,
        page: u32,
        page_size: u32,
        user_id: Option<Uuid>,
        status: Option<OrderStatus>,
    ) -> Result<OrderPage, GatewayError> {
        let user_filter = user_id.map_or_else(String::new, |id| format!("&user_id={id}"));
        let status_filter =
            status.map_or_else(String::new, |status| format!("&status={}", status.as_str()));
        let url = format!(
            "{}/api/v1/orders?page={page}&page_size={page_size}{user_filter}{status_filter}",
            self.base_url
        );
        let response = self
            .client
            .get(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 200)?
            .json::<OrderPage>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn create_order(&self, request: CreateOrderRequest) -> Result<OrderResponse, GatewayError> {
        let url = format!("{}/api/v1/orders", self.base_url);
        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.token)
            .json(&request)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 201)?
            .json::<OrderResponse>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn update_order(
        &self,
        id: Uuid,
        request: UpdateOrderRequest,
    ) -> Result<OrderResponse, GatewayError> {
        let url = format!("{}/api/v1/orders/{id}", self.base_url);
        let response = self
            .client
            .patch(&url)
            .bearer_auth(&self.token)
            .json(&request)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 200)?
            .json::<OrderResponse>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn delete_order(&self, id: Uuid) -> Result<(), GatewayError> {
        let url = format!("{}/api/v1/orders/{id}", self.base_url);
        let response = self
            .client
            .delete(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 204)?;
        Ok(())
    }

    fn login(&self, request: LoginRequest) -> Result<LoginResponse, GatewayError> {
        let url = format!("{}/api/v1/auth/login", self.base_url);
        let response = self
            .client
            .post(&url)
            .json(&request)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 200)?
            .json::<LoginResponse>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    fn logout(&self) -> Result<(), GatewayError> {
        let url = format!("{}/api/v1/auth/logout", self.base_url);
        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 204)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread::{self, JoinHandle},
    };

    use super::*;

    /// 启动只响应一次的本地 HTTP 服务，返回服务地址和捕获到的完整请求文本。
    fn serve_once(
        status_line: &'static str,
        content_type: &'static str,
        body: &'static str,
    ) -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let addr = listener.local_addr().expect("listener address");
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept test connection");
            let mut request = Vec::new();
            let mut buffer = [0_u8; 1024];
            loop {
                let read = stream.read(&mut buffer).expect("read test request");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request);
                if let Some(index) = text.find("\r\n\r\n") {
                    let content_length = text[..index]
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    if request.len() >= index + 4 + content_length {
                        break;
                    }
                }
            }

            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream
                .write_all(response.as_bytes())
                .expect("write test response");
            String::from_utf8_lossy(&request).into_owned()
        });
        (format!("http://{addr}"), handle)
    }

    fn gateway(base_url: String, token: &str) -> HttpGateway {
        HttpGateway::new(base_url, token.to_owned()).expect("build gateway")
    }

    #[test]
    fn list_users_attaches_bearer_token_and_query() {
        let body = r#"{"items":[],"page":2,"page_size":10,"total":0}"#;
        let (base_url, handle) = serve_once("200 OK", "application/json", body);

        let page = gateway(base_url, "secret-token")
            .list_users(2, 10)
            .expect("list users succeeds");

        assert_eq!(page.page, 2);
        assert_eq!(page.page_size, 10);
        assert!(page.items.is_empty());
        assert_eq!(page.total, 0);

        let request = handle.join().expect("mock server finished");
        assert!(request.starts_with("GET /api/v1/users?page=2&page_size=10 HTTP/1.1"));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer secret-token")
        );
    }

    #[test]
    fn create_user_posts_json_and_parses_created_user() {
        let body = r#"{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","name":"Alice","email":"alice@example.com","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
        let (base_url, handle) = serve_once("201 Created", "application/json", body);

        let user = gateway(base_url, "secret-token")
            .create_user(CreateUserRequest {
                name: "Alice".to_owned(),
                email: "alice@example.com".to_owned(),
            })
            .expect("create user succeeds");

        assert_eq!(user.name, "Alice");
        assert_eq!(user.email, "alice@example.com");

        let request = handle.join().expect("mock server finished");
        assert!(request.starts_with("POST /api/v1/users HTTP/1.1"));
        assert!(request.contains(r#""name":"Alice""#));
        assert!(request.contains(r#""email":"alice@example.com""#));
    }

    #[test]
    fn delete_user_accepts_no_content() {
        let (base_url, handle) = serve_once("204 No Content", "text/plain", "");

        gateway(base_url, "secret-token")
            .delete_user(Uuid::nil())
            .expect("delete user succeeds");

        let request = handle.join().expect("mock server finished");
        assert!(
            request
                .starts_with("DELETE /api/v1/users/00000000-0000-0000-0000-000000000000 HTTP/1.1")
        );
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer secret-token")
        );
    }

    #[test]
    fn maps_unauthorized_and_business_errors() {
        let body = r#"{"code":"VALIDATION_ERROR","message":"名称不能为空","field":"name"}"#;
        let (base_url, handle) = serve_once("422 Unprocessable Entity", "application/json", body);

        let error = gateway(base_url, "secret-token")
            .list_users(1, 10)
            .expect_err("422 should fail");
        assert!(matches!(
            error,
            GatewayError::Api { ref code, ref message }
                if code == "VALIDATION_ERROR" && message == "名称不能为空"
        ));
        handle.join().expect("mock server finished");

        let (base_url, handle) = serve_once("401 Unauthorized", "application/json", "{}");
        let error = gateway(base_url, "wrong-token")
            .list_users(1, 10)
            .expect_err("401 should fail");
        assert!(matches!(error, GatewayError::Unauthorized));
        handle.join().expect("mock server finished");
    }

    #[test]
    fn rejects_base_url_without_http_scheme() {
        assert!(HttpGateway::new("localhost:3000".to_owned(), "token".to_owned()).is_err());
        assert!(HttpGateway::new("https://".to_owned(), "token".to_owned()).is_err());
        assert!(HttpGateway::new("http://localhost:3000/".to_owned(), "token".to_owned()).is_ok());
    }

    #[test]
    fn update_user_patches_json_body() {
        let body = r#"{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","name":"Alice","email":"new@example.com","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
        let (base_url, handle) = serve_once("200 OK", "application/json", body);

        let user = gateway(base_url, "secret-token")
            .update_user(
                Uuid::nil(),
                UpdateUserRequest {
                    name: None,
                    email: Some("new@example.com".to_owned()),
                },
            )
            .expect("update user succeeds");

        assert_eq!(user.email, "new@example.com");
        let request = handle.join().expect("mock server finished");
        assert!(
            request
                .starts_with("PATCH /api/v1/users/00000000-0000-0000-0000-000000000000 HTTP/1.1")
        );
        assert!(request.contains(r#"{"email":"new@example.com"}"#));
    }

    #[test]
    fn market_and_position_requests_use_expected_paths_and_payloads() {
        let body = r#"{"items":[],"page":1,"page_size":10,"total":0}"#;
        let (base_url, handle) = serve_once("200 OK", "application/json", body);
        gateway(base_url, "secret-token")
            .list_market_quotes(1, 10)
            .expect("list market quotes succeeds");
        let request = handle.join().expect("mock server finished");
        assert!(request.starts_with("GET /api/v1/market/quotes?page=1&page_size=10 HTTP/1.1"));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer secret-token")
        );

        let body = r#"{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","symbol":"AAPL","name":"Apple","price":"189.12","change_percent":"1.25","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
        let (base_url, handle) = serve_once("201 Created", "application/json", body);
        let quote = gateway(base_url, "secret-token")
            .create_market_quote(CreateMarketQuoteRequest {
                symbol: "AAPL".to_owned(),
                name: "Apple".to_owned(),
                price: rust_decimal::Decimal::new(18912, 2),
                change_percent: rust_decimal::Decimal::new(125, 2),
            })
            .expect("create market quote succeeds");
        assert_eq!(quote.symbol, "AAPL");
        assert_eq!(quote.price, rust_decimal::Decimal::new(18912, 2));
        let request = handle.join().expect("mock server finished");
        assert!(request.starts_with("POST /api/v1/market/quotes HTTP/1.1"));
        assert!(request.contains(r#""price":"189.12""#));
        assert!(request.contains(r#""change_percent":"1.25""#));

        let body = r#"{"items":[],"page":1,"page_size":10,"total":0}"#;
        let (base_url, handle) = serve_once("200 OK", "application/json", body);
        gateway(base_url, "secret-token")
            .list_positions(1, 10, Some(Uuid::nil()))
            .expect("list positions succeeds");
        let request = handle.join().expect("mock server finished");
        assert!(request.starts_with(
            "GET /api/v1/positions?page=1&page_size=10&user_id=00000000-0000-0000-0000-000000000000 HTTP/1.1"
        ));

        let body = r#"{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","user_id":"00000000-0000-0000-0000-000000000000","symbol":"AAPL","quantity":10,"avg_cost":"180.25","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
        let (base_url, handle) = serve_once("201 Created", "application/json", body);
        let position = gateway(base_url, "secret-token")
            .create_position(CreatePositionRequest {
                user_id: Uuid::nil(),
                symbol: "AAPL".to_owned(),
                quantity: 10,
                avg_cost: rust_decimal::Decimal::new(18025, 2),
            })
            .expect("create position succeeds");
        assert_eq!(position.quantity, 10);
        let request = handle.join().expect("mock server finished");
        assert!(request.starts_with("POST /api/v1/positions HTTP/1.1"));
        assert!(request.contains(r#""avg_cost":"180.25""#));
    }

    #[test]
    fn order_requests_use_expected_paths_and_status_payloads() {
        let body = r#"{"items":[],"page":1,"page_size":10,"total":0}"#;
        let (base_url, handle) = serve_once("200 OK", "application/json", body);
        gateway(base_url, "secret-token")
            .list_orders(1, 10, Some(Uuid::nil()), Some(OrderStatus::Pending))
            .expect("list orders succeeds");
        let request = handle.join().expect("mock server finished");
        assert!(request.starts_with(
            "GET /api/v1/orders?page=1&page_size=10&user_id=00000000-0000-0000-0000-000000000000&status=pending HTTP/1.1"
        ));

        let body = r#"{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","user_id":"00000000-0000-0000-0000-000000000000","symbol":"AAPL","side":"buy","quantity":10,"price":"189.12","status":"filled","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
        let (base_url, handle) = serve_once("200 OK", "application/json", body);
        let order = gateway(base_url, "secret-token")
            .update_order(
                Uuid::nil(),
                UpdateOrderRequest {
                    status: OrderStatus::Filled,
                },
            )
            .expect("update order succeeds");
        assert_eq!(order.status, OrderStatus::Filled);
        let request = handle.join().expect("mock server finished");
        assert!(
            request
                .starts_with("PATCH /api/v1/orders/00000000-0000-0000-0000-000000000000 HTTP/1.1")
        );
        assert!(request.contains(r#"{"status":"filled"}"#));
    }

    #[test]
    fn login_posts_credentials_without_bearer_token() {
        let body = r#"{"token":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","expires_at":"2026-01-02T00:00:00Z","user":{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","name":"Alice","email":"alice@example.com","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}}"#;
        let (base_url, handle) = serve_once("200 OK", "application/json", body);
        let response = gateway(base_url, "unused")
            .login(LoginRequest {
                email: "alice@example.com".to_owned(),
                password: "secret-password".to_owned(),
            })
            .expect("login succeeds");
        assert_eq!(response.user.email, "alice@example.com");
        assert_eq!(response.token.len(), 64);
        let request = handle.join().expect("mock server finished");
        assert!(request.starts_with("POST /api/v1/auth/login HTTP/1.1"));
        assert!(request.contains(r#""email":"alice@example.com""#));
        assert!(!request.to_ascii_lowercase().contains("authorization:"));
    }

    #[test]
    fn falls_back_to_http_error_when_body_is_not_json() {
        let (base_url, handle) = serve_once("500 Internal Server Error", "text/plain", "boom");

        let error = gateway(base_url, "secret-token")
            .list_users(1, 10)
            .expect_err("500 should fail");
        assert!(matches!(
            error,
            GatewayError::Api { ref code, ref message }
                if code == "HTTP_ERROR" && message == "boom"
        ));
        handle.join().expect("mock server finished");
    }
}
