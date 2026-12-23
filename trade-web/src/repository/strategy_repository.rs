//! 策略配置仓储 trait 和 PostgreSQL 实现。
//!
//! 策略主信息存储在 `bus_strategies`，策略类型与参数通过资源表
//! `bus_resources` 关联，参数值存放在 `bus_strategy_parameters`
//! （不建立数据库外键），由仓储在事务中维护一致性。

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde_json::{Map, Value};
use sqlx::{FromRow, PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::{
    RepositoryError,
    resource_repository::{RESOURCE_TYPE_STRATEGY_TYPE, ensure_resource},
};
use trade_domain::models::strategy::Strategy;

/// 策略配置局部更新命令；`None` 字段表示保持原值。
#[derive(Debug, Clone, Default)]
pub struct StrategyUpdate {
    /// 新策略名称。
    pub name: Option<String>,
    /// 新策略类型。
    pub strategy_type: Option<String>,
    /// 新策略交易对。
    pub symbol: Option<String>,
    /// 新策略参数 JSON 对象。
    pub parameters: Option<Value>,
}

/// 策略配置数据访问抽象，所有查询均排除已软删除记录。
pub trait StrategyRepository: Send + Sync {
    /// 按偏移量返回一页活跃策略配置，并返回总数。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<Strategy>, i64), RepositoryError>>;

    /// 根据 UUID 查询活跃策略配置。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<Strategy>, RepositoryError>>;

    /// 插入新策略配置并登记策略类型资源。
    ///
    /// # Errors
    ///
    /// 名称唯一索引冲突返回 [`RepositoryError::Conflict`]；其他数据库错误返回
    /// [`RepositoryError::Database`]。
    fn create(&self, strategy: Strategy) -> BoxFuture<'_, Result<Strategy, RepositoryError>>;

    /// 局部更新活跃策略配置；不存在或已删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 名称唯一索引冲突返回 [`RepositoryError::Conflict`]；其他数据库错误返回
    /// [`RepositoryError::Database`]。
    fn update(
        &self,
        id: Uuid,
        update: StrategyUpdate,
    ) -> BoxFuture<'_, Result<Option<Strategy>, RepositoryError>>;

    /// 软删除活跃策略配置并清理其参数。
    ///
    /// # Errors
    ///
    /// 数据库写入失败时返回 [`RepositoryError::Database`]。
    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>>;
}

#[derive(Debug, Clone)]
/// 基于 PostgreSQL 连接池的策略配置仓储。
pub struct PgStrategyRepository {
    pool: PgPool,
}

impl PgStrategyRepository {
    /// 使用已有连接池创建仓储实例。
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl StrategyRepository for PgStrategyRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<Strategy>, i64), RepositoryError>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, StrategyRow>(
                r#"
                SELECT s.id, s.name, r.resource_key AS strategy_type, s.symbol,
                       s.created_at, s.updated_at
                FROM bus_strategies s
                JOIN bus_resources r
                  ON r.id = s.strategy_type_id AND r.deleted_at IS NULL
                WHERE s.deleted_at IS NULL
                ORDER BY s.created_at ASC, s.id ASC
                LIMIT $1 OFFSET $2
                "#,
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;

            let total = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM bus_strategies WHERE deleted_at IS NULL",
            )
            .fetch_one(&self.pool)
            .await?;

            if rows.is_empty() {
                return Ok((Vec::new(), total));
            }
            let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
            let mut parameters = load_parameters_for_ids(&self.pool, &ids).await?;
            let strategies = rows
                .into_iter()
                .map(|row| {
                    let parameters = parameters
                        .remove(&row.id)
                        .unwrap_or_else(|| Value::Object(Map::new()));
                    decode_strategy(row, parameters)
                })
                .collect();
            Ok((strategies, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<Strategy>, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, StrategyRow>(
                r#"
                SELECT s.id, s.name, r.resource_key AS strategy_type, s.symbol,
                       s.created_at, s.updated_at
                FROM bus_strategies s
                JOIN bus_resources r
                  ON r.id = s.strategy_type_id AND r.deleted_at IS NULL
                WHERE s.id = $1 AND s.deleted_at IS NULL
                "#,
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
            let Some(row) = row else {
                return Ok(None);
            };
            let parameters = load_parameters_for_ids(&self.pool, &[row.id])
                .await?
                .remove(&row.id)
                .unwrap_or_else(|| Value::Object(Map::new()));
            Ok(Some(decode_strategy(row, parameters)))
        })
    }

    fn create(&self, strategy: Strategy) -> BoxFuture<'_, Result<Strategy, RepositoryError>> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let strategy_type_id = ensure_resource(
                &mut tx,
                RESOURCE_TYPE_STRATEGY_TYPE,
                &strategy.strategy_type,
                None,
            )
            .await?;
            let row = sqlx::query_as::<_, StrategyRecordRow>(
                r#"
                INSERT INTO bus_strategies (
                    id, name, strategy_type_id, symbol, created_at, updated_at
                )
                VALUES ($1, $2, $3, $4, $5, $6)
                RETURNING id, name, symbol, created_at, updated_at
                "#,
            )
            .bind(strategy.id)
            .bind(&strategy.name)
            .bind(strategy_type_id)
            .bind(&strategy.symbol)
            .bind(strategy.created_at)
            .bind(strategy.updated_at)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_write_error)?;
            replace_parameters(&mut tx, row.id, &strategy.parameters).await?;
            tx.commit().await?;
            Ok(decode_created_strategy(row, strategy))
        })
    }

    fn update(
        &self,
        id: Uuid,
        update: StrategyUpdate,
    ) -> BoxFuture<'_, Result<Option<Strategy>, RepositoryError>> {
        let StrategyUpdate {
            name,
            strategy_type,
            symbol,
            parameters,
        } = update;
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let current = sqlx::query_as::<_, CurrentStrategyRow>(
                r#"
                SELECT s.strategy_type_id, r.resource_key AS strategy_type
                FROM bus_strategies s
                JOIN bus_resources r
                  ON r.id = s.strategy_type_id AND r.deleted_at IS NULL
                WHERE s.id = $1 AND s.deleted_at IS NULL
                FOR UPDATE OF s
                "#,
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
            let Some(current) = current else {
                return Ok(None);
            };

            let (target_type_id, target_type) = if let Some(strategy_type) = strategy_type {
                let resource_id =
                    ensure_resource(&mut tx, RESOURCE_TYPE_STRATEGY_TYPE, &strategy_type, None)
                        .await?;
                (resource_id, strategy_type)
            } else {
                (current.strategy_type_id, current.strategy_type)
            };

            let row = sqlx::query_as::<_, StrategyRecordRow>(
                r#"
                UPDATE bus_strategies
                SET name = COALESCE($2, name),
                    strategy_type_id = $3,
                    symbol = COALESCE($4, symbol),
                    updated_at = NOW()
                WHERE id = $1 AND deleted_at IS NULL
                RETURNING id, name, symbol, created_at, updated_at
                "#,
            )
            .bind(id)
            .bind(name)
            .bind(target_type_id)
            .bind(symbol)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_write_error)?;
            let Some(row) = row else {
                return Ok(None);
            };

            let parameters = if let Some(parameters) = parameters {
                replace_parameters(&mut tx, id, &parameters).await?;
                parameters
            } else {
                load_parameters_for_ids(&mut *tx, &[id])
                    .await?
                    .remove(&id)
                    .unwrap_or_else(|| Value::Object(Map::new()))
            };
            tx.commit().await?;
            Ok(Some(Strategy {
                id: row.id,
                name: row.name,
                strategy_type: target_type,
                symbol: row.symbol,
                parameters,
                created_at: row.created_at,
                updated_at: row.updated_at,
            }))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let deleted = sqlx::query_scalar::<_, Uuid>(
                r#"
                UPDATE bus_strategies
                SET deleted_at = NOW(), updated_at = NOW()
                WHERE id = $1 AND deleted_at IS NULL
                RETURNING id
                "#,
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
            if deleted.is_none() {
                return Ok(false);
            }
            sqlx::query("DELETE FROM bus_strategy_parameters WHERE strategy_id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(true)
        })
    }
}

async fn replace_parameters(
    tx: &mut Transaction<'_, Postgres>,
    strategy_id: Uuid,
    parameters: &Value,
) -> Result<(), RepositoryError> {
    sqlx::query("DELETE FROM bus_strategy_parameters WHERE strategy_id = $1")
        .bind(strategy_id)
        .execute(&mut **tx)
        .await?;
    let Some(object) = parameters.as_object() else {
        return Ok(());
    };
    let now = Utc::now();
    for (key, value) in object {
        let value_text = serde_json::to_string(value)
            .map_err(|error| RepositoryError::Database(sqlx::Error::Decode(Box::new(error))))?;
        sqlx::query(
            r#"
            INSERT INTO bus_strategy_parameters (
                id, strategy_id, param_key, param_value, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(strategy_id)
        .bind(key)
        .bind(value_text)
        .bind(now)
        .bind(now)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn load_parameters_for_ids<'e, E>(
    executor: E,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Value>, RepositoryError>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let rows = sqlx::query_as::<_, StrategyParameterRow>(
        r#"
        SELECT strategy_id, param_key, param_value
        FROM bus_strategy_parameters
        WHERE strategy_id = ANY($1)
        ORDER BY strategy_id ASC, param_key ASC
        "#,
    )
    .bind(ids)
    .fetch_all(executor)
    .await?;

    let mut grouped: HashMap<Uuid, Map<String, Value>> = HashMap::new();
    for row in rows {
        let value: Value = serde_json::from_str(&row.param_value)
            .map_err(|error| RepositoryError::Database(sqlx::Error::Decode(Box::new(error))))?;
        grouped
            .entry(row.strategy_id)
            .or_default()
            .insert(row.param_key, value);
    }
    Ok(grouped
        .into_iter()
        .map(|(id, parameters)| (id, Value::Object(parameters)))
        .collect())
}

fn map_write_error(error: sqlx::Error) -> RepositoryError {
    if error
        .as_database_error()
        .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
    {
        RepositoryError::Conflict
    } else {
        RepositoryError::Database(error)
    }
}

#[derive(Debug, FromRow)]
struct StrategyRow {
    id: Uuid,
    name: String,
    strategy_type: String,
    symbol: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct StrategyRecordRow {
    id: Uuid,
    name: String,
    symbol: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct CurrentStrategyRow {
    strategy_type_id: Uuid,
    strategy_type: String,
}

#[derive(Debug, FromRow)]
struct StrategyParameterRow {
    strategy_id: Uuid,
    param_key: String,
    param_value: String,
}

fn decode_strategy(row: StrategyRow, parameters: Value) -> Strategy {
    Strategy {
        id: row.id,
        name: row.name,
        strategy_type: row.strategy_type,
        symbol: row.symbol,
        parameters,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

fn decode_created_strategy(row: StrategyRecordRow, source: Strategy) -> Strategy {
    Strategy {
        id: row.id,
        name: row.name,
        strategy_type: source.strategy_type,
        symbol: row.symbol,
        parameters: source.parameters,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}
