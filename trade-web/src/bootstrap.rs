//! API 与未来后台运行模式共用的启动基础设施。
//!
//! 本模块集中处理日志、数据库连接、迁移、状态装配和退出信号，避免不同进程
//! 入口重复实现相同的启动流程。

use anyhow::Context;
use flexi_logger::{
    Age, Cleanup, Criterion, FileSpec, Naming,
    writers::{FileLogWriter, FileLogWriterHandle},
};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tracing::info;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

use crate::{
    config::{Config, DEFAULT_LOG_FILTER, LogFormat},
    health::PgReadinessCheck,
    repository::{
        MarketQuoteRepository, OrderRepository, PgMarketQuoteRepository, PgOrderRepository,
        PgPositionRepository, PgStrategyRepository, PgStrategyTemplateRepository, PgUserRepository,
        PositionRepository, StrategyRepository, StrategyTemplateRepository, UserRepository,
        backtest_repository::PgBacktestRepository, migrate,
    },
    services::{
        AuthService, BacktestService, ExchangeService, MarketQuoteService, OrderService,
        PositionService, StrategyService, StrategyTemplateService, UserService,
    },
    state::{AppServices, AppSettings, AppState},
};

/// 日志后台写入守卫，必须在进程退出前保持存活。
///
/// drop 顺序很重要：先由 `WorkerGuard` 刷新非阻塞写入线程中的缓冲日志，
/// 再由文件句柄关闭底层日志文件。
pub struct LogGuards {
    _worker: WorkerGuard,
    _file_handle: FileLogWriterHandle,
}

/// 初始化日志过滤器和输出目标。
///
/// 日志同时写入标准输出和滚动文件：文件位于 [`Config::log_dir`] 指定目录，
/// 文件名自带日期（例如 `trade-web_2026-12-18.log`）。达到每日边界或大小上限
/// 时切换到新的时间戳文件，并最多保留 `log_max_files` 个日志文件。日志格式
/// 和过滤级别来自 [`Config::log_format`] 与 [`Config::log_filter`]。
///
/// 返回的 [`LogGuards`] 必须持有到进程退出，否则会导致日志丢失或文件提前关闭。
///
/// # Errors
///
/// 日志目录无法创建、日志路径非法或日志文件无法打开时返回错误。
pub fn init_tracing(config: &Config) -> anyhow::Result<LogGuards> {
    let filter = EnvFilter::try_new(&config.log_filter)
        .unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG_FILTER));

    std::fs::create_dir_all(&config.log_dir).with_context(|| {
        format!(
            "failed to create log directory: {}",
            config.log_dir.display()
        )
    })?;
    let log_path = config.log_dir.join(&config.log_file_name);
    let log_path_display = log_path.display().to_string();
    let file_spec = FileSpec::try_from(log_path)
        .with_context(|| format!("invalid log file path: {log_path_display}"))?;
    // 按日或达到大小上限时滚动；文件名包含日期时间，避免覆盖历史日志。
    let (file_writer, file_handle) = FileLogWriter::builder(file_spec)
        .rotate(
            Criterion::AgeOrSize(Age::Day, config.log_max_size_bytes),
            Naming::TimestampsCustomFormat {
                current_infix: None,
                format: "%Y-%m-%d",
            },
            Cleanup::KeepLogFiles(config.log_max_files),
        )
        .append()
        .cleanup_in_background_thread(false)
        .try_build_with_handle()
        .with_context(|| format!("failed to open log file: {log_path_display}"))?;
    // 放在独立线程写入，避免日志 I/O 阻塞请求处理。
    let (non_blocking, worker_guard) = tracing_appender::non_blocking(file_writer);

    if config.log_format == LogFormat::Json {
        let stdout_layer = fmt::layer()
            .json()
            .flatten_event(true)
            .with_current_span(true)
            .with_writer(std::io::stdout);
        let file_layer = fmt::layer()
            .json()
            .flatten_event(true)
            .with_current_span(true)
            .with_writer(non_blocking);
        tracing_subscriber::registry()
            .with(filter)
            .with(stdout_layer)
            .with(file_layer)
            .init();
    } else {
        let stdout_layer = fmt::layer().with_writer(std::io::stdout);
        // 文件不需要终端颜色转义符。
        let file_layer = fmt::layer().with_ansi(false).with_writer(non_blocking);
        tracing_subscriber::registry()
            .with(filter)
            .with(stdout_layer)
            .with(file_layer)
            .init();
    }

    Ok(LogGuards {
        _worker: worker_guard,
        _file_handle: file_handle,
    })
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
pub fn postgres_state(
    pool: PgPool,
    settings: AppSettings,
    exchange_service: ExchangeService,
) -> AppState {
    let user_repository: std::sync::Arc<dyn UserRepository> =
        std::sync::Arc::new(PgUserRepository::new(pool.clone()));
    let market_repository: std::sync::Arc<dyn MarketQuoteRepository> =
        std::sync::Arc::new(PgMarketQuoteRepository::new(pool.clone()));
    let position_repository: std::sync::Arc<dyn PositionRepository> =
        std::sync::Arc::new(PgPositionRepository::new(pool.clone()));
    let order_repository: std::sync::Arc<dyn OrderRepository> =
        std::sync::Arc::new(PgOrderRepository::new(pool.clone()));
    let strategy_repository: std::sync::Arc<dyn StrategyRepository> =
        std::sync::Arc::new(PgStrategyRepository::new(pool.clone()));
    let strategy_template_repository: std::sync::Arc<dyn StrategyTemplateRepository> =
        std::sync::Arc::new(PgStrategyTemplateRepository::new(pool.clone()));

    let user_service = UserService::new(user_repository.clone());
    let auth_service = AuthService::new(user_repository.clone());
    let market_service = MarketQuoteService::new(market_repository.clone());
    let position_service = PositionService::new(
        position_repository,
        user_repository.clone(),
        market_repository,
    );
    let order_service = OrderService::new(order_repository, user_repository);
    let strategy_service = StrategyService::new(strategy_repository);
    let strategy_template_service = StrategyTemplateService::new(strategy_template_repository);
    let backtest_repository = std::sync::Arc::new(PgBacktestRepository::new(pool.clone()));
    let backtest_service = BacktestService::new(
        backtest_repository,
        exchange_service.clone(),
        strategy_service.clone(),
    );
    let readiness = std::sync::Arc::new(PgReadinessCheck::new(pool));
    AppState::new(
        AppServices {
            user: user_service,
            auth: auth_service,
            market: market_service,
            exchange: exchange_service,
            position: position_service,
            order: order_service,
            strategy: strategy_service,
            strategy_template: strategy_template_service,
            backtest: backtest_service,
        },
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
