//! 基于 `reqwest` 阻塞客户端的网关实现。
//!
//! 本模块只负责传输细节（URL 拼接、Bearer 头、状态码与错误映射）；各业务域的
//! 接口实现拆分在同目录的领域子模块中，避免单文件同时承担所有资源逻辑。

mod auth;
mod backtest;
mod exchange_account;
mod market;
mod order;
mod position;
mod strategy;
mod strategy_template;
#[cfg(test)]
mod tests;

use std::time::Duration;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::gateway::GatewayError;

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
    /// 服务地址末尾多余的 `/` 和 `/api/v1` 前缀会被剔除：每个请求已经自带
    /// `/api/v1/...`，允许两种写法可以避免拼出 `/api/v1/api/v1/...` 而得到 404。
    ///
    /// # Errors
    ///
    /// 服务地址缺少 `http://`/`https://` 或主机名，或 HTTP 客户端构造失败时
    /// 返回 [`GatewayError::Network`]。
    pub fn new(base_url: String, token: String) -> Result<Self, GatewayError> {
        let base_url = base_url.trim().trim_end_matches('/');
        // 只剔除一层版本前缀，保留部署方自定义的其它路径前缀。
        let base_url = base_url.strip_suffix("/api/v1").unwrap_or(base_url);
        let has_scheme = base_url.starts_with("http://") || base_url.starts_with("https://");
        let has_host = base_url
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty());
        if !has_scheme || !has_host {
            return Err(GatewayError::Network(
                "服务地址必须以 http:// 或 https:// 开头".to_owned(),
            ));
        }
        let base_url = base_url.to_owned();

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

    fn url(&self, path: &str) -> String {
        format!("{}/api/v1{path}", self.base_url)
    }

    fn authed(
        &self,
        builder: reqwest::blocking::RequestBuilder,
    ) -> reqwest::blocking::RequestBuilder {
        builder.bearer_auth(&self.token)
    }

    fn finish<T: DeserializeOwned>(
        response: Result<reqwest::blocking::Response, GatewayError>,
    ) -> Result<T, GatewayError> {
        response?
            .json::<T>()
            .map_err(|error| GatewayError::Network(error.to_string()))
    }

    /// 发送带认证的 GET 请求并解析 JSON 响应。
    pub(crate) fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, GatewayError> {
        let response = self
            .authed(self.client.get(self.url(path)))
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))
            .and_then(|response| Self::check(response, 200));
        Self::finish(response)
    }

    /// 发送带认证且携带查询参数的 GET 请求并解析 JSON 响应。
    pub(crate) fn get_query<T: DeserializeOwned, Q: Serialize + ?Sized>(
        &self,
        path: &str,
        query: &Q,
    ) -> Result<T, GatewayError> {
        let response = self
            .authed(self.client.get(self.url(path)).query(query))
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))
            .and_then(|response| Self::check(response, 200));
        Self::finish(response)
    }

    /// 发送带认证的 JSON 请求并解析响应。
    pub(crate) fn send_json<T: DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: &B,
        success: u16,
    ) -> Result<T, GatewayError> {
        let response = self
            .authed(self.client.request(method, self.url(path)).json(body))
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))
            .and_then(|response| Self::check(response, success));
        Self::finish(response)
    }

    /// 发送带认证的 DELETE 请求并校验无响应体状态码。
    pub(crate) fn delete(&self, path: &str) -> Result<(), GatewayError> {
        let response = self
            .authed(self.client.delete(self.url(path)))
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 204)?;
        Ok(())
    }

    /// 发送无需认证的 JSON POST 请求（用于登录）。
    pub(crate) fn post_public<T: DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        success: u16,
    ) -> Result<T, GatewayError> {
        let response = self
            .client
            .post(self.url(path))
            .json(body)
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))
            .and_then(|response| Self::check(response, success));
        Self::finish(response)
    }
}
