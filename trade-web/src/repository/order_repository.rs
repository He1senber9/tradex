//! 委托单仓储 trait 和 PostgreSQL 实现。

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use sqlx::{
    FromRow, Row,
    postgres::{PgPool, PgRow},
};
use uuid::Uuid;

use super::RepositoryError;
use trade_domain::models::order::{Order, OrderSide, OrderStatus};

/// 委托单状态更新命令。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderStatusUpdate {
    /// 目标状态。
    pub status: OrderStatus,
}

/// 委托单数据访问抽象。
///
/// 所有查询均排除已软删除委托单。
pub trait OrderRepository: Send + Sync {
    /// 按偏移量返回一页活跃委托单，并同时返回总数。
    ///
    /// `status` 为数据库存储的小写状态字符串。
    ///
    /// # Errors
    ///
    /// 查询列表或统计总数时发生数据库错误会返回 [`RepositoryError::Database`]。
    fn list(
        &self,
        limit: i64,
        offset: i64,
        user_id: Option<Uuid>,
        status: Option<String>,
    ) -> BoxFuture<'_, Result<(Vec<Order>, i64), RepositoryError>>;

    /// 根据 UUID 查询活跃委托单；不存在或已软删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<Order>, RepositoryError>>;

    /// 插入一个新委托单并返回数据库实际保存的记录。
    ///
    /// # Errors
    ///
    /// 数据库写入失败时返回 [`RepositoryError::Database`]。
    fn create(&self, order: Order) -> BoxFuture<'_, Result<Order, RepositoryError>>;

    /// 更新活跃委托单状态；不存在或已软删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 数据库写入失败时返回 [`RepositoryError::Database`]。
    fn update_status(
        &self,
        id: Uuid,
        update: OrderStatusUpdate,
    ) -> BoxFuture<'_, Result<Option<Order>, RepositoryError>>;

    /// 软删除活跃委托单。
    ///
    /// 返回 `true` 表示本次完成了删除；返回 `false` 表示委托单不存在或已删除。
    ///
    /// # Errors
    ///
    /// 更新删除标记失败时返回 [`RepositoryError::Database`]。
    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>>;
}

#[derive(Debug, Clone)]
/// 基于 PostgreSQL 连接池的委托单仓储。
pub struct PgOrderRepository {
    pool: PgPool,
}

impl PgOrderRepository {
    /// 使用已有连接池创建仓储实例。
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl OrderRepository for PgOrderRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
        user_id: Option<Uuid>,
        status: Option<String>,
    ) -> BoxFuture<'_, Result<(Vec<Order>, i64), RepositoryError>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, OrderRow>(
                r#"
                SELECT id, user_id, symbol, side, quantity, price, status, created_at, updated_at
                FROM bus_orders
                WHERE deleted_at IS NULL
                  AND ($3::uuid IS NULL OR user_id = $3)
                  AND ($4::text IS NULL OR status = $4)
                ORDER BY created_at ASC, id ASC
                LIMIT $1 OFFSET $2
                "#,
            )
            .bind(limit)
            .bind(offset)
            .bind(user_id)
            .bind(status.clone())
            .fetch_all(&self.pool)
            .await?;
            let orders = rows
                .into_iter()
                .map(decode_order)
                .collect::<Result<Vec<_>, _>>()?;

            let total = sqlx::query_scalar::<_, i64>(
                r#"
                SELECT COUNT(*)
                FROM bus_orders
                WHERE deleted_at IS NULL
                  AND ($1::uuid IS NULL OR user_id = $1)
                  AND ($2::text IS NULL OR status = $2)
                "#,
            )
            .bind(user_id)
            .bind(status)
            .fetch_one(&self.pool)
            .await?;

            Ok((orders, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<Order>, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, OrderRow>(
                r#"
                SELECT id, user_id, symbol, side, quantity, price, status, created_at, updated_at
                FROM bus_orders
                WHERE id = $1 AND deleted_at IS NULL
                "#,
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

            row.map(decode_order).transpose().map_err(Into::into)
        })
    }

    fn create(&self, order: Order) -> BoxFuture<'_, Result<Order, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, OrderRow>(
                r#"
                INSERT INTO bus_orders (
                    id, user_id, symbol, side, quantity, price, status, created_at, updated_at
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                RETURNING id, user_id, symbol, side, quantity, price, status, created_at, updated_at
                "#,
            )
            .bind(order.id)
            .bind(order.user_id)
            .bind(order.symbol)
            .bind(order.side.as_str())
            .bind(order.quantity)
            .bind(order.price)
            .bind(order.status.as_str())
            .bind(order.created_at)
            .bind(order.updated_at)
            .fetch_one(&self.pool)
            .await?;

            decode_order(row).map_err(Into::into)
        })
    }

    fn update_status(
        &self,
        id: Uuid,
        update: OrderStatusUpdate,
    ) -> BoxFuture<'_, Result<Option<Order>, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, OrderRow>(
                r#"
                UPDATE bus_orders
                SET status = $2, updated_at = NOW()
                WHERE id = $1 AND deleted_at IS NULL
                RETURNING id, user_id, symbol, side, quantity, price, status, created_at, updated_at
                "#,
            )
            .bind(id)
            .bind(update.status.as_str())
            .fetch_optional(&self.pool)
            .await?;

            row.map(decode_order).transpose().map_err(Into::into)
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async move {
            let result = sqlx::query(
                r#"
                UPDATE bus_orders
                SET deleted_at = NOW(), updated_at = NOW()
                WHERE id = $1 AND deleted_at IS NULL
                "#,
            )
            .bind(id)
            .execute(&self.pool)
            .await?;

            Ok(result.rows_affected() == 1)
        })
    }
}

/// PostgreSQL 行解码的本地承接结构。
struct OrderRow {
    id: Uuid,
    user_id: Uuid,
    symbol: String,
    side: String,
    quantity: i64,
    price: Decimal,
    status: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl FromRow<'_, PgRow> for OrderRow {
    fn from_row(row: &PgRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            id: row.try_get("id")?,
            user_id: row.try_get("user_id")?,
            symbol: row.try_get("symbol")?,
            side: row.try_get("side")?,
            quantity: row.try_get("quantity")?,
            price: row.try_get("price")?,
            status: row.try_get("status")?,
            created_at: row.try_get::<DateTime<Utc>, _>("created_at")?,
            updated_at: row.try_get::<DateTime<Utc>, _>("updated_at")?,
        })
    }
}

#[derive(Debug, thiserror::Error)]
#[error("invalid order enum value")]
struct InvalidOrderEnum;

fn decode_order(row: OrderRow) -> Result<Order, sqlx::Error> {
    let side = OrderSide::parse(&row.side).ok_or_else(|| sqlx::Error::ColumnDecode {
        index: "side".to_owned(),
        source: Box::new(InvalidOrderEnum),
    })?;
    let status = OrderStatus::parse(&row.status).ok_or_else(|| sqlx::Error::ColumnDecode {
        index: "status".to_owned(),
        source: Box::new(InvalidOrderEnum),
    })?;

    Ok(Order {
        id: row.id,
        user_id: row.user_id,
        symbol: row.symbol,
        side,
        quantity: row.quantity,
        price: row.price,
        status,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}
