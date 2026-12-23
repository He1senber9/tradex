//! 交易所请求代理配置仓储。

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use sqlx::{FromRow, PgPool};

use super::RepositoryError;
use trade_contract::models::exchange_account::ExchangeProxySetting;

/// 交易所请求代理配置存取抽象。
pub(crate) trait ExchangeProxyRepository: Send + Sync {
    /// 读取已持久化的代理配置；从未保存过时返回 `None`。
    fn load(&self) -> BoxFuture<'_, Result<Option<ExchangeProxySetting>, RepositoryError>>;

    /// 保存代理配置并返回更新后的记录。
    fn save(
        &self,
        enabled: bool,
        proxy_url: String,
        updated_at: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<ExchangeProxySetting, RepositoryError>>;
}

/// 基于 PostgreSQL 的代理配置仓储。
#[derive(Debug, Clone)]
pub(crate) struct PgExchangeProxyRepository {
    pool: PgPool,
}

impl PgExchangeProxyRepository {
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, FromRow)]
struct ExchangeProxyRow {
    enabled: bool,
    proxy_url: String,
    updated_at: DateTime<Utc>,
}

impl From<ExchangeProxyRow> for ExchangeProxySetting {
    fn from(row: ExchangeProxyRow) -> Self {
        Self {
            enabled: row.enabled,
            proxy_url: row.proxy_url,
            updated_at: row.updated_at,
        }
    }
}

impl ExchangeProxyRepository for PgExchangeProxyRepository {
    fn load(&self) -> BoxFuture<'_, Result<Option<ExchangeProxySetting>, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, ExchangeProxyRow>(
                r#"
                SELECT enabled, proxy_url, updated_at
                FROM bus_exchange_proxy_settings
                WHERE id = 1
                "#,
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(row.map(ExchangeProxySetting::from))
        })
    }

    fn save(
        &self,
        enabled: bool,
        proxy_url: String,
        updated_at: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<ExchangeProxySetting, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, ExchangeProxyRow>(
                r#"
                INSERT INTO bus_exchange_proxy_settings (id, enabled, proxy_url, updated_at)
                VALUES (1, $1, $2, $3)
                ON CONFLICT (id) DO UPDATE
                SET enabled = EXCLUDED.enabled,
                    proxy_url = EXCLUDED.proxy_url,
                    updated_at = EXCLUDED.updated_at
                RETURNING enabled, proxy_url, updated_at
                "#,
            )
            .bind(enabled)
            .bind(proxy_url)
            .bind(updated_at)
            .fetch_one(&self.pool)
            .await?;
            Ok(ExchangeProxySetting::from(row))
        })
    }
}
