//! 账户收益历史缓存仓储。

use chrono::{DateTime, NaiveDate, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::RepositoryError;
use trade_domain::models::exchange_account::{ExchangeProfitDailyPoint, ExchangeProfitEvent};

/// 收益缓存键的归属前缀，隔离共享 Token 与登录用户的缓存数据。
pub(crate) const SERVICE_OWNER_KEY: &str = "service";

/// 账户收益事件缓存抽象。
pub(crate) trait ProfitHistoryStore: Send + Sync {
    fn load_events(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeProfitEvent>, RepositoryError>>;

    fn save_events(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        events: Vec<ExchangeProfitEvent>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>>;

    fn load_synced_at(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
    ) -> BoxFuture<'_, Result<Option<DateTime<Utc>>, RepositoryError>>;

    fn save_synced_at(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        synced_at: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>>;

    fn load_daily_points(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        start_date: NaiveDate,
        end_date: NaiveDate,
    ) -> BoxFuture<'_, Result<Vec<ExchangeProfitDailyPoint>, RepositoryError>>;

    fn save_daily_points(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        points: Vec<ExchangeProfitDailyPoint>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>>;
}

/// 基于 PostgreSQL 的收益事件仓储。
#[derive(Debug, Clone)]
pub(crate) struct PgProfitHistoryStore {
    pool: PgPool,
}

impl PgProfitHistoryStore {
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl ProfitHistoryStore for PgProfitHistoryStore {
    fn load_events(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeProfitEvent>, RepositoryError>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, ProfitEventRow>(
                r#"
                SELECT source_key, event_time, amount
                FROM bus_account_profit_events
                WHERE owner_key = $1 AND account_id = $2 AND exchange = $3
                  AND event_time >= $4 AND event_time <= $5
                ORDER BY event_time ASC
                "#,
            )
            .bind(owner_key)
            .bind(account_id)
            .bind(exchange)
            .bind(start)
            .bind(end)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|row| ExchangeProfitEvent {
                    source_key: row.source_key,
                    timestamp: row.event_time,
                    amount: row.amount,
                })
                .collect())
        })
    }

    fn save_events(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        events: Vec<ExchangeProfitEvent>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>> {
        Box::pin(async move {
            let window = 1_000;
            let mut tx = self.pool.begin().await?;
            for chunk in events.chunks(window) {
                for event in chunk {
                    let now = Utc::now();
                    sqlx::query(
                        r#"
                        INSERT INTO bus_account_profit_events (
                            id, owner_key, account_id, exchange, source_key, event_time, amount,
                            created_at, updated_at
                        )
                        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)
                        ON CONFLICT (owner_key, account_id, exchange, source_key)
                        DO UPDATE SET amount = EXCLUDED.amount,
                                      event_time = EXCLUDED.event_time,
                                      updated_at = EXCLUDED.updated_at
                        "#,
                    )
                    .bind(Uuid::new_v4())
                    .bind(&owner_key)
                    .bind(account_id)
                    .bind(&exchange)
                    .bind(&event.source_key)
                    .bind(event.timestamp)
                    .bind(event.amount)
                    .bind(now)
                    .execute(&mut *tx)
                    .await?;
                }
            }
            tx.commit().await?;
            Ok(())
        })
    }

    fn load_synced_at(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
    ) -> BoxFuture<'_, Result<Option<DateTime<Utc>>, RepositoryError>> {
        Box::pin(async move {
            let synced_at = sqlx::query_scalar::<_, DateTime<Utc>>(
                r#"
                SELECT synced_at
                FROM bus_account_profit_syncs
                WHERE owner_key = $1 AND account_id = $2 AND exchange = $3
                "#,
            )
            .bind(owner_key)
            .bind(account_id)
            .bind(exchange)
            .fetch_optional(&self.pool)
            .await?;
            Ok(synced_at)
        })
    }

    fn save_synced_at(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        synced_at: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>> {
        Box::pin(async move {
            let now = Utc::now();
            sqlx::query(
                r#"
                INSERT INTO bus_account_profit_syncs (
                    id, owner_key, account_id, exchange, synced_at, created_at, updated_at
                )
                VALUES ($1, $2, $3, $4, $5, $6, $6)
                ON CONFLICT (owner_key, account_id, exchange)
                DO UPDATE SET synced_at = EXCLUDED.synced_at,
                              updated_at = EXCLUDED.updated_at
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(owner_key)
            .bind(account_id)
            .bind(exchange)
            .bind(synced_at)
            .bind(now)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
    }
    fn load_daily_points(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        start_date: NaiveDate,
        end_date: NaiveDate,
    ) -> BoxFuture<'_, Result<Vec<ExchangeProfitDailyPoint>, RepositoryError>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, ProfitDailyRow>(
                r#"
                SELECT profit_date, profit
                FROM bus_account_profit_daily_points
                WHERE owner_key = $1 AND account_id = $2 AND exchange = $3
                  AND profit_date >= $4 AND profit_date <= $5
                ORDER BY profit_date ASC
                "#,
            )
            .bind(owner_key)
            .bind(account_id)
            .bind(exchange)
            .bind(start_date)
            .bind(end_date)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|row| ExchangeProfitDailyPoint {
                    date: row.profit_date,
                    profit: row.profit,
                })
                .collect())
        })
    }

    fn save_daily_points(
        &self,
        owner_key: String,
        account_id: Uuid,
        exchange: String,
        points: Vec<ExchangeProfitDailyPoint>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            for point in points {
                let now = Utc::now();
                sqlx::query(
                    r#"
                    INSERT INTO bus_account_profit_daily_points (
                        id, owner_key, account_id, exchange, profit_date, profit,
                        created_at, updated_at
                    )
                    VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
                    ON CONFLICT (owner_key, account_id, exchange, profit_date)
                    DO UPDATE SET profit = EXCLUDED.profit,
                                  updated_at = EXCLUDED.updated_at
                    "#,
                )
                .bind(Uuid::new_v4())
                .bind(&owner_key)
                .bind(account_id)
                .bind(&exchange)
                .bind(point.date)
                .bind(point.profit)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            Ok(())
        })
    }
}

#[derive(Debug, FromRow)]
struct ProfitDailyRow {
    profit_date: NaiveDate,
    profit: Decimal,
}

#[derive(Debug, FromRow)]
struct ProfitEventRow {
    source_key: String,
    event_time: DateTime<Utc>,
    amount: Decimal,
}
