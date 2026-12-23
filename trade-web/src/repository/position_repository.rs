//! 持仓仓储 trait 和 PostgreSQL 实现。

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
use trade_domain::models::position::Position;

/// 持仓局部更新命令；`None` 字段表示保持原值。
#[derive(Debug, Clone, Default)]
pub struct PositionUpdate {
    /// 新持仓数量。
    pub quantity: Option<i64>,
    /// 新平均成本价。
    pub avg_cost: Option<Decimal>,
}

/// 持仓数据访问抽象。
///
/// 所有查询均排除已软删除持仓。
pub trait PositionRepository: Send + Sync {
    /// 按偏移量返回一页活跃持仓，并同时返回活跃持仓总数。
    ///
    /// `user_id` 为 `Some` 时只返回该用户的持仓。
    ///
    /// # Errors
    ///
    /// 查询列表或统计总数时发生数据库错误会返回 [`RepositoryError::Database`]。
    fn list(
        &self,
        limit: i64,
        offset: i64,
        user_id: Option<Uuid>,
    ) -> BoxFuture<'_, Result<(Vec<Position>, i64), RepositoryError>>;

    /// 根据 UUID 查询活跃持仓；不存在或已软删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<Position>, RepositoryError>>;

    /// 插入一个新持仓并返回数据库实际保存的记录。
    ///
    /// # Errors
    ///
    /// 用户与交易代码唯一索引冲突返回 [`RepositoryError::Conflict`]；其他数据库
    /// 错误返回 [`RepositoryError::Database`]。
    fn create(&self, position: Position) -> BoxFuture<'_, Result<Position, RepositoryError>>;

    /// 局部更新活跃持仓；不存在或已软删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 数据库写失败时返回 [`RepositoryError::Database`]。
    fn update(
        &self,
        id: Uuid,
        update: PositionUpdate,
    ) -> BoxFuture<'_, Result<Option<Position>, RepositoryError>>;

    /// 软删除活跃持仓。
    ///
    /// 返回 `true` 表示本次完成了删除；返回 `false` 表示持仓不存在或已删除。
    ///
    /// # Errors
    ///
    /// 更新删除标记失败时返回 [`RepositoryError::Database`]。
    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>>;
}

#[derive(Debug, Clone)]
/// 基于 PostgreSQL 连接池的持仓仓储。
pub struct PgPositionRepository {
    pool: PgPool,
}

impl PgPositionRepository {
    /// 使用已有连接池创建仓储实例。
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl PositionRepository for PgPositionRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
        user_id: Option<Uuid>,
    ) -> BoxFuture<'_, Result<(Vec<Position>, i64), RepositoryError>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, PositionRow>(
                r#"
                SELECT id, user_id, symbol, quantity, avg_cost, created_at, updated_at
                FROM bus_positions
                WHERE deleted_at IS NULL
                  AND ($3::uuid IS NULL OR user_id = $3)
                ORDER BY created_at ASC, id ASC
                LIMIT $1 OFFSET $2
                "#,
            )
            .bind(limit)
            .bind(offset)
            .bind(user_id)
            .fetch_all(&self.pool)
            .await?;
            let positions: Vec<Position> = rows.into_iter().map(Position::from).collect();

            let total = sqlx::query_scalar::<_, i64>(
                r#"
                SELECT COUNT(*)
                FROM bus_positions
                WHERE deleted_at IS NULL
                  AND ($1::uuid IS NULL OR user_id = $1)
                "#,
            )
            .bind(user_id)
            .fetch_one(&self.pool)
            .await?;

            Ok((positions, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<Position>, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, PositionRow>(
                r#"
                SELECT id, user_id, symbol, quantity, avg_cost, created_at, updated_at
                FROM bus_positions
                WHERE id = $1 AND deleted_at IS NULL
                "#,
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

            Ok(row.map(Position::from))
        })
    }

    fn create(&self, position: Position) -> BoxFuture<'_, Result<Position, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, PositionRow>(
                r#"
                INSERT INTO bus_positions (
                    id, user_id, symbol, quantity, avg_cost, created_at, updated_at
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                RETURNING id, user_id, symbol, quantity, avg_cost, created_at, updated_at
                "#,
            )
            .bind(position.id)
            .bind(position.user_id)
            .bind(position.symbol)
            .bind(position.quantity)
            .bind(position.avg_cost)
            .bind(position.created_at)
            .bind(position.updated_at)
            .fetch_one(&self.pool)
            .await
            .map_err(map_database_error)?;

            Ok(Position::from(row))
        })
    }

    fn update(
        &self,
        id: Uuid,
        update: PositionUpdate,
    ) -> BoxFuture<'_, Result<Option<Position>, RepositoryError>> {
        let PositionUpdate { quantity, avg_cost } = update;
        Box::pin(async move {
            let row = sqlx::query_as::<_, PositionRow>(
                r#"
                UPDATE bus_positions
                SET quantity = COALESCE($2, quantity),
                    avg_cost = COALESCE($3, avg_cost),
                    updated_at = NOW()
                WHERE id = $1 AND deleted_at IS NULL
                RETURNING id, user_id, symbol, quantity, avg_cost, created_at, updated_at
                "#,
            )
            .bind(id)
            .bind(quantity)
            .bind(avg_cost)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_database_error)?;

            Ok(row.map(Position::from))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async move {
            let result = sqlx::query(
                r#"
                UPDATE bus_positions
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
struct PositionRow {
    id: Uuid,
    user_id: Uuid,
    symbol: String,
    quantity: i64,
    avg_cost: Decimal,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl FromRow<'_, PgRow> for PositionRow {
    fn from_row(row: &PgRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            id: row.try_get("id")?,
            user_id: row.try_get("user_id")?,
            symbol: row.try_get("symbol")?,
            quantity: row.try_get("quantity")?,
            avg_cost: row.try_get("avg_cost")?,
            created_at: row.try_get::<DateTime<Utc>, _>("created_at")?,
            updated_at: row.try_get::<DateTime<Utc>, _>("updated_at")?,
        })
    }
}

impl From<PositionRow> for Position {
    fn from(row: PositionRow) -> Self {
        Self {
            id: row.id,
            user_id: row.user_id,
            symbol: row.symbol,
            quantity: row.quantity,
            avg_cost: row.avg_cost,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}
