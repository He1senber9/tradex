//! 行情报价仓储 trait 和 PostgreSQL 实现。

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use sqlx::{
    FromRow, Row,
    postgres::{PgPool, PgRow},
};
use uuid::Uuid;

use super::RepositoryError;
use super::user_repository::map_database_error;
use trade_domain::models::market::MarketQuote;

/// 行情报价局部更新命令；`None` 字段表示保持原值。
#[derive(Debug, Clone, Default)]
pub struct MarketQuoteUpdate {
    /// 新展示名称。
    pub name: Option<String>,
    /// 新价格。
    pub price: Option<Decimal>,
    /// 新涨跌幅百分比。
    pub change_percent: Option<Decimal>,
}

/// 行情报价数据访问抽象。
pub trait MarketQuoteRepository: Send + Sync {
    /// 按偏移量返回一页行情报价，并同时返回总数。
    ///
    /// # Errors
    ///
    /// 查询列表或统计总数时发生数据库错误会返回 [`RepositoryError::Database`]。
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<MarketQuote>, i64), RepositoryError>>;

    /// 根据 UUID 查询行情报价；不存在时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<MarketQuote>, RepositoryError>>;

    /// 按交易代码批量查询行情报价。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn find_by_symbols(
        &self,
        symbols: &[String],
    ) -> BoxFuture<'_, Result<Vec<MarketQuote>, RepositoryError>>;

    /// 插入一个新行情报价并返回数据库实际保存的记录。
    ///
    /// # Errors
    ///
    /// 交易代码唯一索引冲突返回 [`RepositoryError::Conflict`]；其他数据库错误
    /// 返回 [`RepositoryError::Database`]。
    fn create(&self, quote: MarketQuote) -> BoxFuture<'_, Result<MarketQuote, RepositoryError>>;

    /// 局部更新行情报价；不存在时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 数据库写失败时返回 [`RepositoryError::Database`]。
    fn update(
        &self,
        id: Uuid,
        update: MarketQuoteUpdate,
    ) -> BoxFuture<'_, Result<Option<MarketQuote>, RepositoryError>>;

    /// 删除行情报价。
    ///
    /// 返回 `true` 表示本次完成了删除；返回 `false` 表示报价不存在。
    ///
    /// # Errors
    ///
    /// 删除失败时返回 [`RepositoryError::Database`]。
    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>>;
}

#[derive(Debug, Clone)]
/// 基于 PostgreSQL 连接池的行情报价仓储。
pub struct PgMarketQuoteRepository {
    pool: PgPool,
}

impl PgMarketQuoteRepository {
    /// 使用已有连接池创建仓储实例。
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl MarketQuoteRepository for PgMarketQuoteRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<MarketQuote>, i64), RepositoryError>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, MarketQuoteRow>(
                r#"
                SELECT id, symbol, name, price, change_percent, created_at, updated_at
                FROM bus_market_quotes
                ORDER BY symbol ASC, id ASC
                LIMIT $1 OFFSET $2
                "#,
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;
            let quotes: Vec<MarketQuote> = rows.into_iter().map(MarketQuote::from).collect();

            let total = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM bus_market_quotes")
                .fetch_one(&self.pool)
                .await?;

            Ok((quotes, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<MarketQuote>, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, MarketQuoteRow>(
                r#"
                SELECT id, symbol, name, price, change_percent, created_at, updated_at
                FROM bus_market_quotes
                WHERE id = $1
                "#,
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

            Ok(row.map(MarketQuote::from))
        })
    }

    fn find_by_symbols(
        &self,
        symbols: &[String],
    ) -> BoxFuture<'_, Result<Vec<MarketQuote>, RepositoryError>> {
        let symbols = symbols.to_vec();
        Box::pin(async move {
            if symbols.is_empty() {
                return Ok(Vec::new());
            }
            let rows = sqlx::query_as::<_, MarketQuoteRow>(
                r#"
                SELECT id, symbol, name, price, change_percent, created_at, updated_at
                FROM bus_market_quotes
                WHERE symbol = ANY($1)
                "#,
            )
            .bind(&symbols)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows.into_iter().map(MarketQuote::from).collect())
        })
    }

    fn create(&self, quote: MarketQuote) -> BoxFuture<'_, Result<MarketQuote, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, MarketQuoteRow>(
                r#"
                INSERT INTO bus_market_quotes (
                    id, symbol, name, price, change_percent, created_at, updated_at
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                RETURNING id, symbol, name, price, change_percent, created_at, updated_at
                "#,
            )
            .bind(quote.id)
            .bind(quote.symbol)
            .bind(quote.name)
            .bind(quote.price)
            .bind(quote.change_percent)
            .bind(quote.created_at)
            .bind(quote.updated_at)
            .fetch_one(&self.pool)
            .await
            .map_err(map_database_error)?;

            Ok(MarketQuote::from(row))
        })
    }

    fn update(
        &self,
        id: Uuid,
        update: MarketQuoteUpdate,
    ) -> BoxFuture<'_, Result<Option<MarketQuote>, RepositoryError>> {
        let MarketQuoteUpdate {
            name,
            price,
            change_percent,
        } = update;
        Box::pin(async move {
            let row = sqlx::query_as::<_, MarketQuoteRow>(
                r#"
                UPDATE bus_market_quotes
                SET name = COALESCE($2, name),
                    price = COALESCE($3, price),
                    change_percent = COALESCE($4, change_percent),
                    updated_at = NOW()
                WHERE id = $1
                RETURNING id, symbol, name, price, change_percent, created_at, updated_at
                "#,
            )
            .bind(id)
            .bind(name)
            .bind(price)
            .bind(change_percent)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_database_error)?;

            Ok(row.map(MarketQuote::from))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async move {
            let result = sqlx::query("DELETE FROM bus_market_quotes WHERE id = $1")
                .bind(id)
                .execute(&self.pool)
                .await?;

            Ok(result.rows_affected() == 1)
        })
    }
}

/// PostgreSQL 行解码的本地承接结构。
struct MarketQuoteRow {
    id: Uuid,
    symbol: String,
    name: String,
    price: Decimal,
    change_percent: Decimal,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl FromRow<'_, PgRow> for MarketQuoteRow {
    fn from_row(row: &PgRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            id: row.try_get("id")?,
            symbol: row.try_get("symbol")?,
            name: row.try_get("name")?,
            price: row.try_get("price")?,
            change_percent: row.try_get("change_percent")?,
            created_at: row.try_get::<DateTime<Utc>, _>("created_at")?,
            updated_at: row.try_get::<DateTime<Utc>, _>("updated_at")?,
        })
    }
}

impl From<MarketQuoteRow> for MarketQuote {
    fn from(row: MarketQuoteRow) -> Self {
        Self {
            id: row.id,
            symbol: row.symbol,
            name: row.name,
            price: row.price,
            change_percent: row.change_percent,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}
