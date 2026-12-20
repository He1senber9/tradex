//! HTTP API 运行模式。

use anyhow::Context;
use tracing::info;

use crate::{
    bootstrap::{initialize_database, postgres_state, shutdown_signal},
    config::Config,
    http::app,
    repository::profit_history_repository::PgProfitHistoryStore,
    services::ExchangeService,
};

/// 启动 HTTP API，并在收到退出信号后优雅关闭。
///
/// # Errors
///
/// 数据库连接或迁移失败、监听地址无法绑定，或 HTTP 服务运行失败时返回错误。
pub async fn run(config: Config) -> anyhow::Result<()> {
    let pool = initialize_database(&config).await?;
    // 行情页默认展示币安实时行情；客户端不直接访问外部网络。
    let profit_store = std::sync::Arc::new(PgProfitHistoryStore::new(pool.clone()));
    let exchange_service = ExchangeService::binance(
        &config.binance_base_url,
        &config.binance_futures_base_url,
        config.market_proxy_url.as_deref(),
    )
    .context("failed to build exchange HTTP client")?
    .with_profit_store(profit_store);
    let state = postgres_state(pool, config.api_settings(), exchange_service);
    let listener = tokio::net::TcpListener::bind(&config.bind_address)
        .await
        .with_context(|| format!("failed to bind {}", config.bind_address))?;

    info!(address = %config.bind_address, "trade-web started");
    axum::serve(listener, app(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("HTTP server failed")
}
