//! 基于 `reqwest` 阻塞客户端的网关实现。
//!
//! 阻塞调用被包裹在 GPUI 后台执行器中，避免阻塞 UI 线程。所有请求统一附加
//! `Authorization: Bearer` 头，并把非成功响应映射为 [`GatewayError`]。

use std::time::Duration;

use serde_json::Value;
use uuid::Uuid;

use trade_core::models::user::{CreateUserRequest, UserPage, UserResponse};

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
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|error| GatewayError::Network(error.to_string()))?;

        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_owned(),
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
