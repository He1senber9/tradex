//! 回测 K 线缓存与回测记录仓储。
#![allow(clippy::too_many_arguments)]

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::RepositoryError;
use trade_domain::models::backtest::BacktestRun;
use trade_domain::models::market::ExchangeKline;

/// 策略回测 K 线缓存与运行记录数据访问抽象。
pub trait BacktestRepository: Send + Sync {
    /// 按交易所、交易对、周期与时间范围读取缓存的 K 线。
    ///
    /// # Errors
    ///
    /// 数据库查询或解码失败时返回 [`RepositoryError::Database`]。
    fn load_klines(
        &self,
        exchange: String,
        symbol: String,
        interval: String,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, RepositoryError>>;

    /// 批量写入或更新回测 K 线缓存。
    ///
    /// # Errors
    ///
    /// 数据库写入或事务提交失败时返回 [`RepositoryError::Database`]。
    fn save_klines(
        &self,
        exchange: String,
        symbol: String,
        interval: String,
        klines: Vec<ExchangeKline>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>>;

    /// 保存一次回测运行记录。
    ///
    /// # Errors
    ///
    /// 数据库写入失败时返回 [`RepositoryError::Database`]。
    fn save_run(&self, run: BacktestRun) -> BoxFuture<'_, Result<(), RepositoryError>>;

    /// 按创建时间倒序分页查询回测记录，可选按策略实例 ID 过滤。
    ///
    /// # Errors
    ///
    /// 数据库查询或数据解码失败时返回 [`RepositoryError::Database`]。
    fn list(
        &self,
        limit: i64,
        offset: i64,
        strategy_id: Option<Uuid>,
    ) -> BoxFuture<'_, Result<(Vec<BacktestRun>, i64), RepositoryError>>;

    /// 按记录 ID 查询一次回测运行。
    ///
    /// # Errors
    ///
    /// 数据库查询或数据解码失败时返回 [`RepositoryError::Database`]。
    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<BacktestRun>, RepositoryError>>;
}

/// 基于 PostgreSQL 连接池的回测仓储。
#[derive(Debug, Clone)]
pub struct PgBacktestRepository {
    pool: PgPool,
}

impl PgBacktestRepository {
    /// 使用已有连接池创建回测仓储。
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl BacktestRepository for PgBacktestRepository {
    fn load_klines(
        &self,
        exchange: String,
        symbol: String,
        interval: String,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, RepositoryError>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, KlineRow>(
                r#"
                SELECT open_time, open, high, low, close, volume
                FROM bus_klines
                WHERE exchange = $1 AND symbol = $2 AND interval = $3
                  AND open_time >= $4 AND open_time <= $5
                ORDER BY open_time ASC
                "#,
            )
            .bind(exchange)
            .bind(symbol)
            .bind(interval)
            .bind(start)
            .bind(end)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows.into_iter().map(Into::into).collect())
        })
    }

    fn save_klines(
        &self,
        exchange: String,
        symbol: String,
        interval: String,
        klines: Vec<ExchangeKline>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            for kline in klines {
                let now = Utc::now();
                sqlx::query(
                    r#"
                    INSERT INTO bus_klines (
                        id, exchange, symbol, interval, open_time,
                        open, high, low, close, volume, created_at, updated_at
                    )
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$11)
                    ON CONFLICT (exchange, symbol, interval, open_time)
                    DO UPDATE SET open=EXCLUDED.open, high=EXCLUDED.high,
                                  low=EXCLUDED.low, close=EXCLUDED.close,
                                  volume=EXCLUDED.volume, updated_at=EXCLUDED.updated_at
                    "#,
                )
                .bind(Uuid::new_v4())
                .bind(&exchange)
                .bind(&symbol)
                .bind(&interval)
                .bind(kline.open_time)
                .bind(kline.open)
                .bind(kline.high)
                .bind(kline.low)
                .bind(kline.close)
                .bind(kline.volume)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            Ok(())
        })
    }

    fn save_run(&self, run: BacktestRun) -> BoxFuture<'_, Result<(), RepositoryError>> {
        Box::pin(async move {
            sqlx::query(
                r#"
                INSERT INTO bus_backtest_runs (
                    id, strategy_id, strategy_name, strategy_type, symbol, interval,
                    start_time, end_time, initial_capital, fee_rate, slippage_rate,
                    position_ratio, result_json, created_at
                )
                VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
                "#,
            )
            .bind(run.id)
            .bind(run.strategy_id)
            .bind(run.strategy_name)
            .bind(run.strategy_type)
            .bind(run.symbol)
            .bind(run.interval)
            .bind(run.start_time)
            .bind(run.end_time)
            .bind(run.initial_capital)
            .bind(run.fee_rate)
            .bind(run.slippage_rate)
            .bind(run.position_ratio)
            .bind(run.result_json)
            .bind(run.created_at)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
    }

    fn list(
        &self,
        limit: i64,
        offset: i64,
        strategy_id: Option<Uuid>,
    ) -> BoxFuture<'_, Result<(Vec<BacktestRun>, i64), RepositoryError>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, BacktestRunRow>(
                r#"
                SELECT id, strategy_id, strategy_name, strategy_type, symbol, interval,
                       start_time, end_time, initial_capital, fee_rate, slippage_rate,
                       position_ratio, result_json, created_at
                FROM bus_backtest_runs
                WHERE ($3::uuid IS NULL OR strategy_id = $3)
                ORDER BY created_at DESC, id DESC
                LIMIT $1 OFFSET $2
                "#,
            )
            .bind(limit)
            .bind(offset)
            .bind(strategy_id)
            .fetch_all(&self.pool)
            .await?;
            let total = sqlx::query_scalar::<_, i64>(
                r#"
                SELECT COUNT(*)
                FROM bus_backtest_runs
                WHERE ($1::uuid IS NULL OR strategy_id = $1)
                "#,
            )
            .bind(strategy_id)
            .fetch_one(&self.pool)
            .await?;
            Ok((rows.into_iter().map(BacktestRun::from).collect(), total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<BacktestRun>, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, BacktestRunRow>(
                r#"
                SELECT id, strategy_id, strategy_name, strategy_type, symbol, interval,
                       start_time, end_time, initial_capital, fee_rate, slippage_rate,
                       position_ratio, result_json, created_at
                FROM bus_backtest_runs
                WHERE id = $1
                "#,
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
            Ok(row.map(BacktestRun::from))
        })
    }
}

#[derive(Debug, FromRow)]
struct BacktestRunRow {
    id: Uuid,
    strategy_id: Uuid,
    strategy_name: String,
    strategy_type: String,
    symbol: String,
    interval: String,
    start_time: DateTime<Utc>,
    end_time: DateTime<Utc>,
    initial_capital: Decimal,
    fee_rate: Decimal,
    slippage_rate: Decimal,
    position_ratio: Decimal,
    result_json: String,
    created_at: DateTime<Utc>,
}

impl From<BacktestRunRow> for BacktestRun {
    fn from(row: BacktestRunRow) -> Self {
        Self {
            id: row.id,
            strategy_id: row.strategy_id,
            strategy_name: row.strategy_name,
            strategy_type: row.strategy_type,
            symbol: row.symbol,
            interval: row.interval,
            start_time: row.start_time,
            end_time: row.end_time,
            initial_capital: row.initial_capital,
            fee_rate: row.fee_rate,
            slippage_rate: row.slippage_rate,
            position_ratio: row.position_ratio,
            result_json: row.result_json,
            created_at: row.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct KlineRow {
    open_time: DateTime<Utc>,
    open: Decimal,
    high: Decimal,
    low: Decimal,
    close: Decimal,
    volume: Decimal,
}

impl From<KlineRow> for ExchangeKline {
    fn from(row: KlineRow) -> Self {
        Self {
            open_time: row.open_time,
            open: row.open,
            high: row.high,
            low: row.low,
            close: row.close,
            volume: row.volume,
        }
    }
}
