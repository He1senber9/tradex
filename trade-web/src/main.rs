//! `trade-web` 可执行程序入口。
//!
//! 本文件只负责加载本地环境变量、初始化日志、读取配置并启动 HTTP 运行模式。
//! 依赖装配和进程生命周期位于 library 中，以便未来 Worker 入口复用。

use trade_web::{bootstrap, config::Config, runtime::api};

/// Application startup entry point.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // `.env` 只用于本地开发；生产环境应由部署系统直接注入环境变量。
    dotenvy::dotenv().ok();
    bootstrap::init_tracing();
    let config = Config::from_env()?;
    api::run(config).await
}
