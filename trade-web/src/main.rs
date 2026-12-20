//! `trade-web` 可执行程序入口。
//!
//! 本文件只负责加载本地环境变量、读取 YAML 配置、初始化日志并启动 HTTP
//! 运行模式。依赖装配和进程生命周期位于 library 中，以便未来 Worker 入口复用。

use trade_web::{bootstrap, config::Config, runtime::api};

/// Application startup entry point.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // `.env` 只提供可选的环境变量覆盖；主要配置来自 config.yml。
    dotenvy::dotenv().ok();
    let config = Config::load()?;
    // 必须在整个运行期间持有日志守卫，保证退出前缓冲区日志落盘。
    let _log_guard = bootstrap::init_tracing(&config)?;
    api::run(config).await
}
