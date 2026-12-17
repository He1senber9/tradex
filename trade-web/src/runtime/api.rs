//! HTTP API 运行模式。

use anyhow::Context;
use tracing::info;

use crate::{
    bootstrap::{initialize_database, postgres_state, shutdown_signal},
    config::Config,
    http::app,
};

/// 启动 HTTP API，并在收到退出信号后优雅关闭。
///
/// # Errors
///
/// 数据库连接或迁移失败、监听地址无法绑定，或 HTTP 服务运行失败时返回错误。
pub async fn run(config: Config) -> anyhow::Result<()> {
    let pool = initialize_database(&config).await?;
    let state = postgres_state(pool, config.api_settings());
    let listener = tokio::net::TcpListener::bind(&config.bind_address)
        .await
        .with_context(|| format!("failed to bind {}", config.bind_address))?;

    info!(address = %config.bind_address, "trade-web started");
    axum::serve(listener, app(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("HTTP server failed")
}
