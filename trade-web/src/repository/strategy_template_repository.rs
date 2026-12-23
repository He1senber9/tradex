//! 策略模板仓储 trait 和 PostgreSQL 实现。
//!
//! 模板的策略类型登记到 `bus_resources` 资源表，便于后续统一做权限控制；
//! 模板参数作为动态配置仍以 JSON 对象保存在模板表中。

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde_json::Value;
use sqlx::{FromRow, PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::{
    RepositoryError,
    resource_repository::{RESOURCE_TYPE_STRATEGY_TYPE, ensure_resource},
};
use trade_domain::models::strategy_template::StrategyTemplate;

/// 策略模板局部更新命令；`None` 字段表示保持原值。
#[derive(Debug, Clone, Default)]
pub struct StrategyTemplateUpdate {
    /// 新模板名称。
    pub name: Option<String>,
    /// 新适用策略类型。
    pub strategy_type: Option<String>,
    /// 新默认参数 JSON 文本。
    pub default_parameters: Option<String>,
}

/// 策略模板数据访问抽象，所有查询均排除已软删除记录。
pub trait StrategyTemplateRepository: Send + Sync {
    /// 按偏移量返回一页活跃策略模板，并返回总数。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<StrategyTemplate>, i64), RepositoryError>>;

    /// 根据 UUID 查询活跃策略模板。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn find_by_id(
        &self,
        id: Uuid,
    ) -> BoxFuture<'_, Result<Option<StrategyTemplate>, RepositoryError>>;

    /// 插入新策略模板。
    ///
    /// # Errors
    ///
    /// 名称唯一索引冲突返回 [`RepositoryError::Conflict`]；其他数据库错误返回
    /// [`RepositoryError::Database`]。
    fn create(
        &self,
        template: StrategyTemplate,
    ) -> BoxFuture<'_, Result<StrategyTemplate, RepositoryError>>;

    /// 局部更新活跃策略模板；不存在或已删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 名称唯一索引冲突返回 [`RepositoryError::Conflict`]；其他数据库错误返回
    /// [`RepositoryError::Database`]。
    fn update(
        &self,
        id: Uuid,
        update: StrategyTemplateUpdate,
    ) -> BoxFuture<'_, Result<Option<StrategyTemplate>, RepositoryError>>;

    /// 软删除活跃策略模板。
    ///
    /// # Errors
    ///
    /// 数据库写入失败时返回 [`RepositoryError::Database`]。
    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>>;
}

#[derive(Debug, Clone)]
/// 基于 PostgreSQL 连接池的策略模板仓储。
pub struct PgStrategyTemplateRepository {
    pool: PgPool,
}

impl PgStrategyTemplateRepository {
    /// 使用已有连接池创建仓储实例。
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl StrategyTemplateRepository for PgStrategyTemplateRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<StrategyTemplate>, i64), RepositoryError>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, StrategyTemplateRow>(
                r#"
                SELECT t.id, t.name, r.resource_key AS strategy_type, t.default_parameters,
                       t.created_at, t.updated_at
                FROM bus_strategy_templates t
                JOIN bus_resources r
                  ON r.id = t.strategy_type_id AND r.deleted_at IS NULL
                WHERE t.deleted_at IS NULL
                ORDER BY t.created_at ASC, t.id ASC
                LIMIT $1 OFFSET $2
                "#,
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;
            let templates = rows
                .into_iter()
                .map(decode_template)
                .collect::<Result<Vec<_>, _>>()?;
            let total = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM bus_strategy_templates WHERE deleted_at IS NULL",
            )
            .fetch_one(&self.pool)
            .await?;
            Ok((templates, total))
        })
    }

    fn find_by_id(
        &self,
        id: Uuid,
    ) -> BoxFuture<'_, Result<Option<StrategyTemplate>, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, StrategyTemplateRow>(
                r#"
                SELECT t.id, t.name, r.resource_key AS strategy_type, t.default_parameters,
                       t.created_at, t.updated_at
                FROM bus_strategy_templates t
                JOIN bus_resources r
                  ON r.id = t.strategy_type_id AND r.deleted_at IS NULL
                WHERE t.id = $1 AND t.deleted_at IS NULL
                "#,
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
            row.map(decode_template).transpose()
        })
    }

    fn create(
        &self,
        template: StrategyTemplate,
    ) -> BoxFuture<'_, Result<StrategyTemplate, RepositoryError>> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let strategy_type_id = ensure_resource(
                &mut tx,
                RESOURCE_TYPE_STRATEGY_TYPE,
                &template.strategy_type,
                None,
            )
            .await?;
            let default_parameters = serde_json::to_string(&template.default_parameters)
                .map_err(|error| RepositoryError::Database(sqlx::Error::Decode(Box::new(error))))?;
            let row = sqlx::query_as::<_, StrategyTemplateRecordRow>(
                r#"
                INSERT INTO bus_strategy_templates (
                    id, name, strategy_type_id, default_parameters, created_at, updated_at
                )
                VALUES ($1, $2, $3, $4, $5, $6)
                RETURNING id, name, default_parameters, created_at, updated_at
                "#,
            )
            .bind(template.id)
            .bind(&template.name)
            .bind(strategy_type_id)
            .bind(default_parameters)
            .bind(template.created_at)
            .bind(template.updated_at)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_write_error)?;
            tx.commit().await?;
            decode_record_template(row, template.strategy_type)
        })
    }

    fn update(
        &self,
        id: Uuid,
        update: StrategyTemplateUpdate,
    ) -> BoxFuture<'_, Result<Option<StrategyTemplate>, RepositoryError>> {
        let StrategyTemplateUpdate {
            name,
            strategy_type,
            default_parameters,
        } = update;
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let current = sqlx::query_as::<_, CurrentTemplateRow>(
                r#"
                SELECT t.strategy_type_id, r.resource_key AS strategy_type,
                       t.default_parameters
                FROM bus_strategy_templates t
                JOIN bus_resources r
                  ON r.id = t.strategy_type_id AND r.deleted_at IS NULL
                WHERE t.id = $1 AND t.deleted_at IS NULL
                FOR UPDATE OF t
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
                (current.strategy_type_id, current.strategy_type.clone())
            };
            let old_parameters: Value = serde_json::from_str(&current.default_parameters)
                .map_err(|error| RepositoryError::Database(sqlx::Error::Decode(Box::new(error))))?;
            let new_parameters: Value = match &default_parameters {
                Some(text) => serde_json::from_str(text).map_err(|error| {
                    RepositoryError::Database(sqlx::Error::Decode(Box::new(error)))
                })?,
                None => old_parameters.clone(),
            };

            let row = sqlx::query_as::<_, StrategyTemplateRecordRow>(
                r#"
                UPDATE bus_strategy_templates
                SET name = COALESCE($2, name),
                    strategy_type_id = $3,
                    default_parameters = COALESCE($4, default_parameters),
                    updated_at = NOW()
                WHERE id = $1 AND deleted_at IS NULL
                RETURNING id, name, default_parameters, created_at, updated_at
                "#,
            )
            .bind(id)
            .bind(name)
            .bind(target_type_id)
            .bind(default_parameters)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_write_error)?;
            let Some(row) = row else {
                return Ok(None);
            };
            sync_strategy_parameters(
                &mut tx,
                target_type_id,
                &old_parameters,
                &new_parameters,
                target_type_id != current.strategy_type_id,
            )
            .await?;
            tx.commit().await?;
            decode_record_template(row, target_type).map(Some)
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async move {
            let result = sqlx::query(
                r#"
                UPDATE bus_strategy_templates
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

/// 模板参数键增删时同步对应策略类型的策略实例参数：
/// 模板删除的参数从实例中删除，模板新增的参数以默认值补充到实例。
async fn sync_strategy_parameters(
    tx: &mut Transaction<'_, Postgres>,
    strategy_type_id: Uuid,
    old_parameters: &Value,
    new_parameters: &Value,
    type_changed: bool,
) -> Result<(), RepositoryError> {
    let old_keys = parameter_keys(old_parameters);
    let new_keys = parameter_keys(new_parameters);

    let removed: Vec<String> = if type_changed {
        Vec::new()
    } else {
        old_keys.difference(&new_keys).cloned().collect()
    };
    if !removed.is_empty() {
        sqlx::query(
            r#"
            DELETE FROM bus_strategy_parameters p
            USING bus_strategies s
            WHERE p.strategy_id = s.id
              AND s.strategy_type_id = $1
              AND s.deleted_at IS NULL
              AND p.param_key = ANY($2)
            "#,
        )
        .bind(strategy_type_id)
        .bind(&removed)
        .execute(&mut **tx)
        .await?;
    }

    let added: Vec<String> = if type_changed {
        new_keys.iter().cloned().collect()
    } else {
        new_keys.difference(&old_keys).cloned().collect()
    };
    if added.is_empty() {
        return Ok(());
    }
    let Some(new_object) = new_parameters.as_object() else {
        return Ok(());
    };
    let strategy_ids = sqlx::query_scalar::<_, Uuid>(
        r#"
        SELECT id
        FROM bus_strategies
        WHERE strategy_type_id = $1 AND deleted_at IS NULL
        "#,
    )
    .bind(strategy_type_id)
    .fetch_all(&mut **tx)
    .await?;
    if strategy_ids.is_empty() {
        return Ok(());
    }

    let now = Utc::now();
    for key in added {
        let Some(value) = new_object.get(&key) else {
            continue;
        };
        let value_text = serde_json::to_string(value)
            .map_err(|error| RepositoryError::Database(sqlx::Error::Decode(Box::new(error))))?;
        for strategy_id in &strategy_ids {
            sqlx::query(
                r#"
                INSERT INTO bus_strategy_parameters (
                    id, strategy_id, param_key, param_value, created_at, updated_at
                )
                SELECT $1, $2, $3, $4, $5, $6
                WHERE NOT EXISTS (
                    SELECT 1
                    FROM bus_strategy_parameters
                    WHERE strategy_id = $2 AND param_key = $3
                )
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(*strategy_id)
            .bind(&key)
            .bind(&value_text)
            .bind(now)
            .bind(now)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

fn parameter_keys(parameters: &Value) -> HashSet<String> {
    parameters
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default()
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
struct StrategyTemplateRow {
    id: Uuid,
    name: String,
    strategy_type: String,
    default_parameters: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct StrategyTemplateRecordRow {
    id: Uuid,
    name: String,
    default_parameters: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct CurrentTemplateRow {
    strategy_type_id: Uuid,
    strategy_type: String,
    default_parameters: String,
}

fn decode_template(row: StrategyTemplateRow) -> Result<StrategyTemplate, RepositoryError> {
    let default_parameters = serde_json::from_str(&row.default_parameters)
        .map_err(|error| RepositoryError::Database(sqlx::Error::Decode(Box::new(error))))?;
    Ok(StrategyTemplate {
        id: row.id,
        name: row.name,
        strategy_type: row.strategy_type,
        default_parameters,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn decode_record_template(
    row: StrategyTemplateRecordRow,
    strategy_type: String,
) -> Result<StrategyTemplate, RepositoryError> {
    let default_parameters = serde_json::from_str(&row.default_parameters)
        .map_err(|error| RepositoryError::Database(sqlx::Error::Decode(Box::new(error))))?;
    Ok(StrategyTemplate {
        id: row.id,
        name: row.name,
        strategy_type,
        default_parameters,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}
