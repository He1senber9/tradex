//! 回测 K 线缓存与回测记录仓储。
#![allow(clippy::too_many_arguments)]

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::RepositoryError;
use trade_domain::models::market::ExchangeKline;

pub(crate) trait BacktestRepository: Send + Sync {
    fn load_klines(
        &self,
        exchange: String,
        symbol: String,
        interval: String,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, RepositoryError>>;

    fn save_klines(
        &self,
        exchange: String,
        symbol: String,
        interval: String,
        klines: Vec<ExchangeKline>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>>;

    fn save_run(
        &self,
        id: Uuid,
        strategy_id: Uuid,
        strategy_name: String,
        strategy_type: String,
        symbol: String,
        interval: String,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        initial_capital: Decimal,
        fee_rate: Decimal,
        slippage_rate: Decimal,
        position_ratio: Decimal,
        result_json: String,
        created_at: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>>;
}

#[derive(Debug, Clone)]
pub(crate) struct PgBacktestRepository {
    pool: PgPool,
}

impl PgBacktestRepository {
    pub(crate) fn new(pool: PgPool) -> Self {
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

    #[allow(clippy::too_many_arguments)]
    fn save_run(
        &self,
        id: Uuid,
        strategy_id: Uuid,
        strategy_name: String,
        strategy_type: String,
        symbol: String,
        interval: String,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        initial_capital: Decimal,
        fee_rate: Decimal,
        slippage_rate: Decimal,
        position_ratio: Decimal,
        result_json: String,
        created_at: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>> {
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
            .bind(id)
            .bind(strategy_id)
            .bind(strategy_name)
            .bind(strategy_type)
            .bind(symbol)
            .bind(interval)
            .bind(start)
            .bind(end)
            .bind(initial_capital)
            .bind(fee_rate)
            .bind(slippage_rate)
            .bind(position_ratio)
            .bind(result_json)
            .bind(created_at)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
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
