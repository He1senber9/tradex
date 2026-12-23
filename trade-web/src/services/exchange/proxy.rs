//! 外部网络请求代理开关与可动态切换的 HTTP 客户端。
//!
//! 代理开关默认关闭：关闭时所有外部网络请求一律直连，不走任何代理；开启时
//! 为每个请求用途构建并缓存走该代理的客户端。

use std::{
    sync::{
        Arc, Mutex as StdMutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use chrono::Utc;
use reqwest::Client;

use crate::error::{AppError, ValidationIssue};
use crate::repository::exchange_proxy_repository::ExchangeProxyRepository;
use trade_contract::models::exchange_account::{
    ExchangeProxySetting, UpdateExchangeProxySettingRequest,
};

/// 默认本地代理地址。
pub(crate) const DEFAULT_EXCHANGE_PROXY_URL: &str = "http://127.0.0.1:7897";
/// 代理地址允许的最大字符数。
const MAX_PROXY_URL_LEN: usize = 512;

/// 运行时代理配置状态，可在请求处理过程中随时读取。
pub(crate) struct ExchangeProxyState {
    enabled: AtomicBool,
    url: RwLock<String>,
}

impl ExchangeProxyState {
    /// 使用初始开关与代理地址创建状态。
    pub(crate) fn new(enabled: bool, url: String) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
            url: RwLock::new(url),
        }
    }

    /// 代理是否开启。
    pub(crate) fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// 当前代理地址。
    pub(crate) fn url(&self) -> String {
        self.url
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// 更新开关与代理地址。
    pub(crate) fn set(&self, enabled: bool, url: String) {
        self.enabled.store(enabled, Ordering::Relaxed);
        *self
            .url
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = url;
    }
}

/// 校验并规范化代理地址。
///
/// # Errors
///
/// 地址为空、过长、不是 `http://` 或 `https://` 开头，或无法解析为合法代理时
/// 返回字段级校验错误。
pub(crate) fn validate_proxy_url(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    let valid_scheme = trimmed.starts_with("http://") || trimmed.starts_with("https://");
    if trimmed.is_empty() || trimmed.len() > MAX_PROXY_URL_LEN || !valid_scheme {
        return Err(AppError::validation(
            Some("proxy_url"),
            ValidationIssue::ExchangeProxyUrlInvalid,
        ));
    }
    reqwest::Proxy::all(trimmed).map_err(|_| {
        AppError::validation(Some("proxy_url"), ValidationIssue::ExchangeProxyUrlInvalid)
    })?;
    Ok(trimmed.to_owned())
}

/// 根据运行时代理开关返回直连或走代理的 HTTP 客户端。
#[derive(Clone)]
pub(crate) struct ExchangeHttpClient {
    inner: Arc<ExchangeHttpClientInner>,
}

struct ExchangeHttpClientInner {
    timeout: Duration,
    proxy: Arc<ExchangeProxyState>,
    direct: Client,
    proxied: StdMutex<Option<(String, Client)>>,
}

impl ExchangeHttpClient {
    /// 创建客户端容器；直连客户端在构造时即建立，代理客户端按需构建并缓存。
    pub(crate) fn new(timeout: Duration, proxy: Arc<ExchangeProxyState>) -> anyhow::Result<Self> {
        let direct = Client::builder().timeout(timeout).build()?;
        Ok(Self {
            inner: Arc::new(ExchangeHttpClientInner {
                timeout,
                proxy,
                direct,
                proxied: StdMutex::new(None),
            }),
        })
    }

    /// 返回当前应使用的客户端；关闭代理时始终返回直连客户端。
    pub(crate) fn client(&self) -> Client {
        if !self.inner.proxy.enabled() {
            return self.inner.direct.clone();
        }
        let proxy_url = self.inner.proxy.url();
        {
            let guard = self
                .inner
                .proxied
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some((cached_url, client)) = guard.as_ref()
                && *cached_url == proxy_url
            {
                return client.clone();
            }
        }
        let proxy = match reqwest::Proxy::all(&proxy_url) {
            Ok(proxy) => proxy,
            Err(error) => {
                tracing::warn!(error = %error, "invalid exchange proxy url, falling back to direct");
                return self.inner.direct.clone();
            }
        };
        match Client::builder()
            .timeout(self.inner.timeout)
            .proxy(proxy)
            .build()
        {
            Ok(client) => {
                let mut guard = self
                    .inner
                    .proxied
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *guard = Some((proxy_url, client.clone()));
                client
            }
            Err(error) => {
                tracing::warn!(
                    error = %error,
                    "failed to build proxied exchange client, falling back to direct"
                );
                self.inner.direct.clone()
            }
        }
    }
}

/// 交易所请求代理配置的读取、校验与立即生效编排服务。
#[derive(Clone)]
pub(crate) struct ExchangeProxyService {
    store: Arc<dyn ExchangeProxyRepository>,
    state: Arc<ExchangeProxyState>,
}

impl ExchangeProxyService {
    /// 使用持久化仓储与运行时状态创建代理配置子服务。
    pub(crate) fn new(
        store: Arc<dyn ExchangeProxyRepository>,
        state: Arc<ExchangeProxyState>,
    ) -> Self {
        Self { store, state }
    }

    /// 读取当前交易所请求代理配置。
    ///
    /// # Errors
    ///
    /// 读取持久化配置失败时返回内部错误。
    pub(crate) async fn exchange_proxy_setting(&self) -> Result<ExchangeProxySetting, AppError> {
        if let Some(stored) = self.store.load().await.map_err(AppError::internal)? {
            self.state.set(stored.enabled, stored.proxy_url.clone());
            return Ok(stored);
        }
        Ok(ExchangeProxySetting {
            enabled: self.state.enabled(),
            proxy_url: self.state.url(),
            updated_at: Utc::now(),
        })
    }

    /// 更新交易所请求代理配置并立即生效。
    ///
    /// # Errors
    ///
    /// 代理地址非法时返回字段校验错误；持久化失败时返回内部错误。
    pub(crate) async fn update_exchange_proxy_setting(
        &self,
        request: UpdateExchangeProxySettingRequest,
    ) -> Result<ExchangeProxySetting, AppError> {
        let proxy_url = validate_proxy_url(&request.proxy_url)?;
        let saved = self
            .store
            .save(request.enabled, proxy_url, Utc::now())
            .await
            .map_err(AppError::internal)?;
        self.state.set(saved.enabled, saved.proxy_url.clone());
        Ok(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_EXCHANGE_PROXY_URL, ExchangeProxyState, validate_proxy_url};

    #[test]
    fn validates_http_proxy_url() {
        assert_eq!(
            validate_proxy_url(" http://127.0.0.1:7897 ").expect("local proxy is valid"),
            DEFAULT_EXCHANGE_PROXY_URL
        );
        assert!(validate_proxy_url("https://proxy.example.com:8443").is_ok());
        assert!(validate_proxy_url("").is_err());
        assert!(validate_proxy_url("127.0.0.1:7897").is_err());
        assert!(validate_proxy_url("socks5://127.0.0.1:1080").is_err());
    }

    #[test]
    fn proxy_state_starts_disabled_and_updates() {
        let state = ExchangeProxyState::new(false, DEFAULT_EXCHANGE_PROXY_URL.to_owned());
        assert!(!state.enabled());
        assert_eq!(state.url(), DEFAULT_EXCHANGE_PROXY_URL);
        state.set(true, "http://127.0.0.1:7890".to_owned());
        assert!(state.enabled());
        assert_eq!(state.url(), "http://127.0.0.1:7890");
    }
}
