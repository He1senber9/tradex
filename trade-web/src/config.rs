//! YAML 配置文件解析，并支持环境变量覆盖。
//!
//! 默认读取当前目录的 `config.yml`，可通过 `CONFIG_FILE` 环境变量指定其他
//! 路径。环境变量优先级高于 YAML 配置，便于容器部署覆盖；本地开发只需编辑
//! YAML 文件。敏感值只保存在进程内，不会写入日志；解析失败应阻止服务启动。

use std::{
    env,
    path::{Path, PathBuf},
    str::FromStr,
    time::Duration,
};

use anyhow::{Context, bail};
use axum::http::HeaderValue;
use serde::Deserialize;
use tracing_subscriber::EnvFilter;

use crate::{i18n::Locale, state::AppSettings};

/// 默认配置文件路径。
const DEFAULT_CONFIG_FILE: &str = "config.yml";
/// 默认日志过滤表达式。
pub(crate) const DEFAULT_LOG_FILTER: &str = "trade_web=info,tower_http=debug";
/// 默认币安行情基址。
///
/// 币安主域名 `api.binance.com` 在部分网络不可达，官方提供的公开行情域名
/// `data-api.binance.vision` 更稳定，部署时可通过
/// `market.binance_base_url` 或 `MARKET_BINANCE_BASE_URL` 覆盖。
pub(crate) const DEFAULT_BINANCE_BASE_URL: &str = "https://data-api.binance.vision";
/// 默认币安 USDⓈ-M 合约接口基址，用于查询调用方账户仓位。
pub(crate) const DEFAULT_BINANCE_FUTURES_BASE_URL: &str = "https://fapi.binance.com";
/// 默认币安现货私有接口基址，用于查询调用方现货账户资产。
///
/// 公开行情镜像域名不支持私有签名接口，因此现货账户查询默认走主域名，
/// 可通过 `market.binance_account_base_url` 或 `MARKET_BINANCE_ACCOUNT_BASE_URL` 覆盖。
pub(crate) const DEFAULT_BINANCE_ACCOUNT_BASE_URL: &str = "https://api.binance.com";
/// 默认币安现货公开行情 WebSocket 基址（直连，不走代理）。
pub(crate) const DEFAULT_BINANCE_STREAM_URL: &str = "wss://data-stream.binance.vision/stream";
/// 默认 OKX 接口基址。
pub(crate) const DEFAULT_OKX_BASE_URL: &str = "https://www.okx.com";

/// 日志输出格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// 适合本地阅读的文本格式。
    Pretty,
    /// 结构化 JSON 格式。
    Json,
}

#[derive(Clone)]
/// 完整启动配置。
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
    /// 日志文件输出目录，默认 `logs`。
    pub log_dir: PathBuf,
    /// 日志文件名基准，实际文件名会插入日期（如 `trade-web_2026-12-18.log`）。
    pub log_file_name: String,
    /// 单个日志文件大小上限（字节），达到后触发滚动。
    pub log_max_size_bytes: u64,
    /// 最多保留的日志文件数量。
    pub log_max_files: usize,
    /// 日志输出格式。
    pub log_format: LogFormat,
    /// 日志过滤表达式（与 `RUST_LOG` 语法一致）。
    pub log_filter: String,
    /// 币安公开行情接口基址，用于行情页的默认实时报价。
    pub binance_base_url: String,
    /// 币安合约账户接口基址，用于仓位管理页查询账户仓位。
    pub binance_futures_base_url: String,
    /// 币安现货账户接口基址，用于查询现货账户资产。
    pub binance_account_base_url: String,
    /// 币安现货公开行情 WebSocket 基址（直连，不走代理）。
    pub binance_stream_url: String,
    /// OKX 公开行情与私有账户接口基址。
    pub okx_base_url: String,
    /// 外部交易所请求代理地址，用于访问受限网络下的币安 / OKX 接口。
    pub market_proxy_url: Option<String>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 手写 Debug 避免 database_url、api_tokens、代理地址等敏感值被日志泄露。
        formatter
            .debug_struct("Config")
            .field("bind_address", &self.bind_address)
            .field("database_url", &"[REDACTED]")
            .field("database_max_connections", &self.database_max_connections)
            .field(
                "api_tokens",
                &format_args!("<{} redacted>", self.api_tokens.len()),
            )
            .field("cors_allowed_origins", &self.cors_allowed_origins)
            .field("request_timeout", &self.request_timeout)
            .field("request_body_limit", &self.request_body_limit)
            .field("default_locale", &self.default_locale)
            .field("log_dir", &self.log_dir)
            .field("log_file_name", &self.log_file_name)
            .field("log_max_size_bytes", &self.log_max_size_bytes)
            .field("log_max_files", &self.log_max_files)
            .field("log_format", &self.log_format)
            .field("log_filter", &self.log_filter)
            .field("binance_base_url", &self.binance_base_url)
            .field("binance_futures_base_url", &self.binance_futures_base_url)
            .field("binance_account_base_url", &self.binance_account_base_url)
            .field("binance_stream_url", &self.binance_stream_url)
            .field("okx_base_url", &self.okx_base_url)
            .field(
                "market_proxy_url",
                &self.market_proxy_url.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

impl Config {
    /// 加载并验证运行配置。
    ///
    /// 默认读取当前目录的 `config.yml`（缺失时允许仅依赖环境变量），也可通过
    /// `CONFIG_FILE` 指定路径。YAML 中必填 `database.url` 和至少 32 字符的
    /// `auth.api_token`（或 `auth.api_tokens` 列表）。同名环境变量（如
    /// `DATABASE_URL`、`API_TOKEN`、`LOG_FORMAT`）会覆盖 YAML 中的对应值。
    ///
    /// # Errors
    ///
    /// 配置文件无法读取或解析、必填项缺失、数值无效或为 0、日志过滤表达式无效、
    /// 语言代码不受支持，或 CORS 来源不是合法 HTTP Header 值时返回错误。
    pub fn load() -> anyhow::Result<Self> {
        let file_config = load_file_config()?;
        let FileConfig {
            server,
            database,
            auth,
            logging,
            market,
        } = file_config;

        let bind_address = env_value("BIND_ADDRESS")?
            .filter(|value| !value.trim().is_empty())
            .or(server.bind_address)
            .unwrap_or_else(|| "0.0.0.0:3000".to_owned());

        let database_url = env_value("DATABASE_URL")?
            .filter(|value| !value.trim().is_empty())
            .or(database.url)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "missing database url: set `database.url` in {DEFAULT_CONFIG_FILE} or DATABASE_URL"
                )
            })?;

        let api_tokens = resolve_api_tokens(env_api_tokens()?, auth)?;
        // 短 Token 更容易被暴力猜测；长度限制只是最低门槛，部署方仍应使用随机值。
        if api_tokens.iter().any(|token| token.len() < 32) {
            bail!("every API token must contain at least 32 characters");
        }

        let database_max_connections = parse_env_number("DATABASE_MAX_CONNECTIONS")?
            .or(database.max_connections)
            .unwrap_or(10);
        if database_max_connections == 0 {
            bail!("database max connections must be greater than zero");
        }

        // 超时和请求体限制用于限制慢请求与内存占用，均必须为正值。
        let request_timeout_seconds = parse_env_number("REQUEST_TIMEOUT_SECONDS")?
            .or(server.request_timeout_seconds)
            .unwrap_or(30);
        let request_timeout = Duration::from_secs(request_timeout_seconds);
        let request_body_limit = parse_env_number("REQUEST_BODY_LIMIT_BYTES")?
            .or(server.request_body_limit_bytes)
            .unwrap_or(64 * 1024);
        if request_body_limit == 0 {
            bail!("request body limit must be greater than zero");
        }

        let default_locale = match env_value("DEFAULT_LOCALE")?
            .filter(|value| !value.trim().is_empty())
            .or(server.default_locale)
        {
            Some(tag) => Locale::from_tag(&tag).with_context(|| {
                format!("unsupported default locale: {tag}; supported values are zh-CN and en-US")
            })?,
            None => Locale::DEFAULT,
        };

        // CORS 使用显式白名单；空列表代表不启用跨域浏览器访问。
        let raw_origins = match env_value("CORS_ALLOWED_ORIGINS")? {
            Some(value) => value
                .split(',')
                .map(str::trim)
                .filter(|origin| !origin.is_empty())
                .map(str::to_owned)
                .collect(),
            None => server.cors_allowed_origins.unwrap_or_default(),
        };
        let cors_allowed_origins = raw_origins
            .into_iter()
            .filter(|origin| !origin.trim().is_empty())
            .map(|origin| {
                HeaderValue::from_str(origin.trim())
                    .with_context(|| format!("invalid CORS origin: {origin}"))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;

        let log_dir = env_value("LOG_DIR")?
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .or(logging.dir)
            .unwrap_or_else(|| PathBuf::from("logs"));
        let log_file_name = env_value("LOG_FILE_NAME")?
            .filter(|value| !value.trim().is_empty())
            .or(logging.file_name)
            .unwrap_or_else(|| "trade-web.log".to_owned());
        if log_file_name.trim().is_empty() {
            bail!("log file name must not be empty");
        }
        let log_max_size_mb = parse_env_number("LOG_MAX_SIZE_MB")?
            .or(logging.max_size_mb)
            .unwrap_or(10);
        if log_max_size_mb == 0 {
            bail!("log max size must be greater than zero");
        }
        let log_max_size_bytes = log_max_size_mb
            .checked_mul(1024 * 1024)
            .ok_or_else(|| anyhow::anyhow!("log max size is too large"))?;
        let log_max_files = parse_env_number("LOG_MAX_FILES")?
            .or(logging.max_files)
            .unwrap_or(7);
        if log_max_files == 0 {
            bail!("log max files must be greater than zero");
        }
        let log_format = match env_value("LOG_FORMAT")?
            .filter(|value| !value.trim().is_empty())
            .or(logging.format)
        {
            Some(value) if value.eq_ignore_ascii_case("json") => LogFormat::Json,
            Some(value)
                if value.eq_ignore_ascii_case("pretty") || value.eq_ignore_ascii_case("text") =>
            {
                LogFormat::Pretty
            }
            Some(value) => {
                bail!("unsupported log format: {value}; supported values are pretty and json")
            }
            None => LogFormat::Pretty,
        };
        let log_filter = env_value("RUST_LOG")?
            .filter(|value| !value.trim().is_empty())
            .or(logging.filter)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_LOG_FILTER.to_owned());
        if EnvFilter::try_new(&log_filter).is_err() {
            bail!("invalid log filter: {log_filter}");
        }

        // 外部行情基址必须是 HTTP(S) 地址，缺省使用币安公开行情镜像域名。
        let binance_base_url = env_value("MARKET_BINANCE_BASE_URL")?
            .filter(|value| !value.trim().is_empty())
            .or(market.binance_base_url)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BINANCE_BASE_URL.to_owned());
        let trimmed_binance_base_url = binance_base_url.trim();
        if !trimmed_binance_base_url.starts_with("http://")
            && !trimmed_binance_base_url.starts_with("https://")
        {
            bail!("market binance base url must start with http:// or https://");
        }
        let binance_base_url = trimmed_binance_base_url.to_owned();

        // 合约账户接口基址同样要求是 HTTP(S) 地址，缺省使用币安合约主域名。
        let binance_futures_base_url = env_value("MARKET_BINANCE_FUTURES_BASE_URL")?
            .filter(|value| !value.trim().is_empty())
            .or(market.binance_futures_base_url)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BINANCE_FUTURES_BASE_URL.to_owned());
        let trimmed_futures_base_url = binance_futures_base_url.trim();
        if !trimmed_futures_base_url.starts_with("http://")
            && !trimmed_futures_base_url.starts_with("https://")
        {
            bail!("market binance futures base url must start with http:// or https://");
        }
        let binance_futures_base_url = trimmed_futures_base_url.to_owned();

        // 现货账户私有接口基址同样要求是 HTTP(S) 地址，缺省使用币安主域名。
        let binance_account_base_url = env_value("MARKET_BINANCE_ACCOUNT_BASE_URL")?
            .filter(|value| !value.trim().is_empty())
            .or(market.binance_account_base_url)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BINANCE_ACCOUNT_BASE_URL.to_owned());
        let trimmed_account_base_url = binance_account_base_url.trim();
        if !trimmed_account_base_url.starts_with("http://")
            && !trimmed_account_base_url.starts_with("https://")
        {
            bail!("market binance account base url must start with http:// or https://");
        }
        let binance_account_base_url = trimmed_account_base_url.to_owned();

        // 币安公开行情 WebSocket 基址默认直连官方公开行情域名。
        let binance_stream_url = env_value("MARKET_BINANCE_STREAM_URL")?
            .filter(|value| !value.trim().is_empty())
            .or(market.binance_stream_url)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BINANCE_STREAM_URL.to_owned());
        let trimmed_stream_url = binance_stream_url.trim();
        if !trimmed_stream_url.starts_with("ws://") && !trimmed_stream_url.starts_with("wss://") {
            bail!("market binance stream url must start with ws:// or wss://");
        }
        let binance_stream_url = trimmed_stream_url.to_owned();

        // OKX 接口基址统一由配置提供，避免服务层直接读取环境变量。
        let okx_base_url = env_value("MARKET_OKX_BASE_URL")?
            .filter(|value| !value.trim().is_empty())
            .or(market.okx_base_url)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_OKX_BASE_URL.to_owned());
        let trimmed_okx_base_url = okx_base_url.trim();
        if !trimmed_okx_base_url.starts_with("http://")
            && !trimmed_okx_base_url.starts_with("https://")
        {
            bail!("market okx base url must start with http:// or https://");
        }
        let okx_base_url = trimmed_okx_base_url.to_owned();

        // 可选 HTTP(S) 代理：优先 MARKET_PROXY_URL / market.proxy_url，
        // 其次回退到常见环境变量 HTTPS_PROXY / HTTP_PROXY / ALL_PROXY。
        let proxy_url = env_value("MARKET_PROXY_URL")?
            .filter(|value| !value.trim().is_empty())
            .or(market.proxy_url.filter(|value| !value.trim().is_empty()))
            .or(env_value("HTTPS_PROXY")?.filter(|value| !value.trim().is_empty()))
            .or(env_value("HTTP_PROXY")?.filter(|value| !value.trim().is_empty()))
            .or(env_value("ALL_PROXY")?.filter(|value| !value.trim().is_empty()));
        let market_proxy_url = match proxy_url {
            Some(url) => {
                let trimmed = url.trim();
                if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
                    bail!("market proxy url must start with http:// or https://");
                }
                Some(trimmed.to_owned())
            }
            None => None,
        };

        Ok(Self {
            bind_address,
            database_url,
            database_max_connections,
            api_tokens,
            cors_allowed_origins,
            request_timeout,
            request_body_limit,
            default_locale,
            log_dir,
            log_file_name,
            log_max_size_bytes,
            log_max_files,
            log_format,
            log_filter,
            binance_base_url,
            binance_futures_base_url,
            binance_account_base_url,
            binance_stream_url,
            okx_base_url,
            market_proxy_url,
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

/// 与 `config.yml` 对应的文件配置结构，所有字段缺省时回退到默认值或环境变量。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    #[serde(default)]
    server: ServerSection,
    #[serde(default)]
    database: DatabaseSection,
    #[serde(default)]
    auth: AuthSection,
    #[serde(default)]
    logging: LoggingSection,
    #[serde(default)]
    market: MarketSection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ServerSection {
    bind_address: Option<String>,
    request_timeout_seconds: Option<u64>,
    request_body_limit_bytes: Option<usize>,
    cors_allowed_origins: Option<Vec<String>>,
    default_locale: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct DatabaseSection {
    url: Option<String>,
    max_connections: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthSection {
    api_token: Option<String>,
    api_tokens: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LoggingSection {
    dir: Option<PathBuf>,
    file_name: Option<String>,
    max_size_mb: Option<u64>,
    max_files: Option<usize>,
    format: Option<String>,
    filter: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarketSection {
    binance_base_url: Option<String>,
    binance_futures_base_url: Option<String>,
    binance_account_base_url: Option<String>,
    binance_stream_url: Option<String>,
    okx_base_url: Option<String>,
    proxy_url: Option<String>,
}

/// 读取配置文件；未设置 `CONFIG_FILE` 且默认文件不存在时返回空配置。
fn load_file_config() -> anyhow::Result<FileConfig> {
    if let Some(path) = env_value("CONFIG_FILE")?.filter(|path| !path.trim().is_empty()) {
        return parse_config_file(Path::new(path.trim()));
    }

    let default_path = Path::new(DEFAULT_CONFIG_FILE);
    if default_path.exists() {
        parse_config_file(default_path)
    } else {
        Ok(FileConfig::default())
    }
}

/// 读取并反序列化指定 YAML 文件。
fn parse_config_file(path: &Path) -> anyhow::Result<FileConfig> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read config file: {}", path.display()))?;
    serde_norway::from_str(&content)
        .with_context(|| format!("failed to parse config file: {}", path.display()))
}

/// 从 `API_TOKENS` 或 `API_TOKEN` 环境变量读取令牌；未配置时返回 `None`。
fn env_api_tokens() -> anyhow::Result<Option<Vec<String>>> {
    if let Some(value) = env_value("API_TOKENS")? {
        let tokens: Vec<String> = value
            .split(',')
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
            .collect();
        if !tokens.is_empty() {
            return Ok(Some(tokens));
        }
    }

    Ok(env_value("API_TOKEN")?
        .map(|token| token.trim().to_owned())
        .filter(|token| !token.is_empty())
        .map(|token| vec![token]))
}

/// 合并环境变量与 YAML 中的 API Token，环境变量优先。
fn resolve_api_tokens(
    env_tokens: Option<Vec<String>>,
    auth: AuthSection,
) -> anyhow::Result<Vec<String>> {
    let file_tokens = match auth.api_tokens {
        Some(tokens) if !tokens.is_empty() => Some(
            tokens
                .into_iter()
                .map(|token| token.trim().to_owned())
                .filter(|token| !token.is_empty())
                .collect::<Vec<_>>(),
        ),
        _ => auth
            .api_token
            .map(|token| token.trim().to_owned())
            .filter(|token| !token.is_empty())
            .map(|token| vec![token]),
    };

    env_tokens
        .or(file_tokens)
        .filter(|tokens| !tokens.is_empty())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "missing API token: set `auth.api_token` in {DEFAULT_CONFIG_FILE} or API_TOKEN"
            )
        })
}

/// 读取环境变量；未设置返回 `None`，非 UTF-8 等读取错误向上返回。
fn env_value(name: &str) -> anyhow::Result<Option<String>> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => {
            Err(error).with_context(|| format!("cannot read environment variable {name}"))
        }
    }
}

/// 解析可选数值环境变量；未设置返回 `None`，格式无效时报错。
fn parse_env_number<T>(name: &str) -> anyhow::Result<Option<T>>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    match env_value(name)? {
        Some(value) => value
            .parse()
            .map(Some)
            .with_context(|| format!("environment variable {name} is invalid")),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Config, FileConfig, LogFormat};
    use crate::i18n::Locale;

    #[test]
    fn parses_full_yaml_configuration() {
        let yaml = r#"
server:
  bind_address: "127.0.0.1:3001"
  request_timeout_seconds: 15
  request_body_limit_bytes: 1024
  cors_allowed_origins:
    - "http://localhost:5173"
  default_locale: "en-US"
database:
  url: "postgres://user:pass@localhost/db"
  max_connections: 4
auth:
  api_token: "token-with-at-least-32-characters!!"
logging:
  dir: "custom-logs"
  file_name: "app.log"
  max_size_mb: 5
  max_files: 3
  format: "json"
  filter: "trade_web=debug"
market:
  binance_base_url: "https://api.binance.com"
  binance_stream_url: "wss://data-stream.binance.vision/stream"
  okx_base_url: "https://www.okx.com"
"#;
        let config: FileConfig = serde_norway::from_str(yaml).expect("yaml should parse");
        assert_eq!(
            config.server.bind_address.as_deref(),
            Some("127.0.0.1:3001")
        );
        assert_eq!(config.server.request_timeout_seconds, Some(15));
        assert_eq!(
            config.database.url.as_deref(),
            Some("postgres://user:pass@localhost/db")
        );
        assert_eq!(config.database.max_connections, Some(4));
        assert_eq!(
            config.auth.api_token.as_deref(),
            Some("token-with-at-least-32-characters!!")
        );
        assert_eq!(config.logging.max_size_mb, Some(5));
        assert_eq!(config.logging.format.as_deref(), Some("json"));
        assert_eq!(
            config.market.binance_base_url.as_deref(),
            Some("https://api.binance.com")
        );
        assert_eq!(
            config.market.binance_stream_url.as_deref(),
            Some("wss://data-stream.binance.vision/stream")
        );
        assert_eq!(
            config.market.okx_base_url.as_deref(),
            Some("https://www.okx.com")
        );
    }

    #[test]
    fn rejects_unknown_yaml_fields() {
        let yaml = "server:\n  unknown_key: 1\n";
        assert!(serde_norway::from_str::<FileConfig>(yaml).is_err());
    }

    #[test]
    fn debug_redacts_sensitive_configuration() {
        let config = Config {
            bind_address: "127.0.0.1:3000".to_owned(),
            database_url: "postgres://user:db-password@localhost/db".to_owned(),
            database_max_connections: 10,
            api_tokens: vec!["token-that-must-not-be-logged-123456".to_owned()],
            cors_allowed_origins: Vec::new(),
            request_timeout: Duration::from_secs(30),
            request_body_limit: 64 * 1024,
            default_locale: Locale::ZhCn,
            log_dir: "logs".into(),
            log_file_name: "trade-web.log".to_owned(),
            log_max_size_bytes: 1024,
            log_max_files: 7,
            log_format: LogFormat::Pretty,
            log_filter: "info".to_owned(),
            binance_base_url: "https://data-api.binance.vision".to_owned(),
            binance_futures_base_url: "https://fapi.binance.com".to_owned(),
            binance_account_base_url: "https://api.binance.com".to_owned(),
            binance_stream_url: "wss://data-stream.binance.vision/stream".to_owned(),
            okx_base_url: "https://www.okx.com".to_owned(),
            market_proxy_url: Some("http://user:proxy-password@127.0.0.1:7897".to_owned()),
        };

        let rendered = format!("{config:?}");
        assert!(!rendered.contains("db-password"));
        assert!(!rendered.contains("token-that-must-not-be-logged"));
        assert!(!rendered.contains("proxy-password"));
        assert!(rendered.contains("[REDACTED]"));
    }
}
