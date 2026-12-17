//! API 与未来后台运行模式共用的启动基础设施。
//!
//! 本模块集中处理日志、数据库连接、迁移、状态装配和退出信号，避免不同进程
//! 入口重复实现相同的启动流程。

use std::env;

use anyhow::Context;
use sqlx::{PgPool, postgres::PgPoolOptions};
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::{
    config::Config,
    health::PgReadinessCheck,
    repository::{
        MarketQuoteRepository, OrderRepository, PgMarketQuoteRepository, PgOrderRepository,
        PgPositionRepository, PgUserRepository, PositionRepository, UserRepository, migrate,
    },
    services::{AuthService, MarketQuoteService, OrderService, PositionService, UserService},
    state::{AppSettings, AppState},
};

/// 初始化日志过滤器和输出格式。
///
/// `RUST_LOG` 可覆盖默认过滤级别；`LOG_FORMAT=json` 启用结构化 JSON 日志，
/// 其他值使用文本日志。
pub fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("trade_web=info,tower_http=debug"));

    if env::var("LOG_FORMAT").is_ok_and(|format| format.eq_ignore_ascii_case("json")) {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .flatten_event(true)
            .with_current_span(true)
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
}

/// 建立 PostgreSQL 连接池并执行内嵌数据库迁移。
///
/// # Errors
///
/// 数据库不可达、连接池配置无效、已有迁移不匹配或迁移 SQL 执行失败时返回错误。
pub async fn initialize_database(config: &Config) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(config.database_max_connections)
        .connect(&config.database_url)
        .await
        .context("failed to connect to PostgreSQL")?;

    // 迁移必须在任何请求进入业务层前完成。
    migrate(&pool)
        .await
        .context("failed to run database migrations")?;

    Ok(pool)
}

/// 使用现有 PostgreSQL 连接池构建生产状态。
///
/// 该函数把 PostgreSQL 仓储、用户服务和数据库就绪检查器绑定到 [`AppState`]，
/// 使 API 与未来 Worker 可以复用相同的依赖装配逻辑。
pub fn postgres_state(pool: PgPool, settings: AppSettings) -> AppState {
    let user_repository: std::sync::Arc<dyn UserRepository> =
        std::sync::Arc::new(PgUserRepository::new(pool.clone()));
    let market_repository: std::sync::Arc<dyn MarketQuoteRepository> =
        std::sync::Arc::new(PgMarketQuoteRepository::new(pool.clone()));
    let position_repository: std::sync::Arc<dyn PositionRepository> =
        std::sync::Arc::new(PgPositionRepository::new(pool.clone()));
    let order_repository: std::sync::Arc<dyn OrderRepository> =
        std::sync::Arc::new(PgOrderRepository::new(pool.clone()));

    let user_service = UserService::new(user_repository.clone());
    let auth_service = AuthService::new(user_repository.clone());
    let market_service = MarketQuoteService::new(market_repository.clone());
    let position_service = PositionService::new(
        position_repository,
        user_repository.clone(),
        market_repository,
    );
    let order_service = OrderService::new(order_repository, user_repository);
    let readiness = std::sync::Arc::new(PgReadinessCheck::new(pool));
    AppState::new(
        user_service,
        auth_service,
        market_service,
        position_service,
        order_service,
        readiness,
        settings,
    )
}

/// 等待 `Ctrl+C`、`SIGINT` 或 `SIGTERM` 后触发进程优雅退出。
pub async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %error, "failed to install Ctrl+C handler");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(error = %error, "failed to install SIGTERM handler");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }

    info!("shutdown signal received");
}
