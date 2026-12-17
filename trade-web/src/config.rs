//! 环境变量配置解析。
//!
//! 配置分为数据库启动参数和 HTTP 运行参数。敏感值只保存在进程内，不会写入
//! 日志；解析失败应阻止服务启动。

use std::{env, str::FromStr, time::Duration};

use anyhow::{Context, bail};
use axum::http::HeaderValue;

use crate::{i18n::Locale, state::AppSettings};

#[derive(Debug, Clone)]
/// 从环境变量读取的完整启动配置。
pub struct Config {
    /// HTTP 服务监听地址，例如 `0.0.0.0:3000`。
    pub bind_address: String,
    /// PostgreSQL 连接字符串。
    pub database_url: String,
    /// PostgreSQL 连接池允许的最大连接数。
    pub database_max_connections: u32,
    // 以下字段包含敏感值或仅由应用组装层使用，因此不暴露公共字段。
    api_tokens: Vec<String>,
    cors_allowed_origins: Vec<HeaderValue>,
    request_timeout: Duration,
    request_body_limit: usize,
    default_locale: Locale,
}

impl Config {
    /// 从进程环境变量读取并验证运行配置。
    ///
    /// 必填变量为 `DATABASE_URL` 和至少 32 字符的 `API_TOKEN`。也可以使用逗号
    /// 分隔的 `API_TOKENS` 配置多个轮换令牌。未提供的可选变量会使用安全且适合
    /// 本地开发的默认值。`DEFAULT_LOCALE` 可选 `zh-CN` 或 `en-US`，用于控制
    /// 请求未提供可匹配的 `Accept-Language` 时的默认响应语言。
    ///
    /// # Errors
    ///
    /// 当必填变量缺失、数值格式无效、连接池大小为 0、请求体限制为 0，或 CORS
    /// 来源不是合法 HTTP Header 值时返回错误。
    pub fn from_env() -> anyhow::Result<Self> {
        // 监听地址允许用默认值覆盖常见本地启动场景，但不能留下空值。
        let bind_address = env::var("BIND_ADDRESS").unwrap_or_else(|_| "0.0.0.0:3000".to_owned());
        let database_url = required_env("DATABASE_URL")?;
        let api_tokens = match env::var("API_TOKENS") {
            Ok(value) if !value.trim().is_empty() => value
                .split(',')
                .map(str::trim)
                .filter(|token| !token.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            _ => vec![required_env("API_TOKEN")?.trim().to_owned()],
        };
        // 短 Token 更容易被暴力猜测；长度限制只是最低门槛，部署方仍应使用随机值。
        if api_tokens.iter().any(|token| token.len() < 32) {
            bail!("every API token must contain at least 32 characters");
        }

        let database_max_connections = parse_env("DATABASE_MAX_CONNECTIONS", 10_u32)?;
        if database_max_connections == 0 {
            bail!("DATABASE_MAX_CONNECTIONS must be greater than zero");
        }

        // 超时和请求体限制用于限制慢请求与内存占用，均必须为正值。
        let request_timeout = Duration::from_secs(parse_env("REQUEST_TIMEOUT_SECONDS", 30_u64)?);
        let request_body_limit = parse_env("REQUEST_BODY_LIMIT_BYTES", 64 * 1024_usize)?;
        if request_body_limit == 0 {
            bail!("REQUEST_BODY_LIMIT_BYTES must be greater than zero");
        }

        let default_locale = match env::var("DEFAULT_LOCALE") {
            Ok(value) => Locale::from_tag(&value).with_context(|| {
                format!("unsupported DEFAULT_LOCALE: {value}; supported values are zh-CN and en-US")
            })?,
            Err(env::VarError::NotPresent) => Locale::DEFAULT,
            Err(error) => return Err(error).context("cannot read DEFAULT_LOCALE"),
        };

        // CORS 使用显式白名单；空列表代表不启用跨域浏览器访问。
        let cors_allowed_origins = env::var("CORS_ALLOWED_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(|origin| {
                HeaderValue::from_str(origin)
                    .with_context(|| format!("invalid CORS origin: {origin}"))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;

        Ok(Self {
            bind_address,
            database_url,
            database_max_connections,
            api_tokens,
            cors_allowed_origins,
            request_timeout,
            request_body_limit,
            default_locale,
        })
    }

    /// 把启动配置转换为应用状态所需的 HTTP 设置。
    pub fn api_settings(&self) -> AppSettings {
        AppSettings {
            api_tokens: self.api_tokens.clone(),
            cors_allowed_origins: self.cors_allowed_origins.clone(),
            request_timeout: self.request_timeout,
            request_body_limit: self.request_body_limit,
            default_locale: self.default_locale,
        }
    }
}

fn required_env(name: &str) -> anyhow::Result<String> {
    // 空字符串通常意味着部署变量漏填，与变量完全缺失同样处理。
    env::var(name)
        .with_context(|| format!("missing required environment variable: {name}"))
        .and_then(|value| {
            if value.trim().is_empty() {
                bail!("environment variable {name} must not be empty");
            }
            Ok(value)
        })
}

fn parse_env<T>(name: &str, default: T) -> anyhow::Result<T>
where
    T: FromStr + Copy,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    // `NotPresent` 使用默认值；其他读取错误（例如非 UTF-8）仍视为配置错误。
    match env::var(name) {
        Ok(value) => value
            .parse()
            .with_context(|| format!("environment variable {name} is invalid")),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(error).with_context(|| format!("cannot read {name}")),
    }
}
