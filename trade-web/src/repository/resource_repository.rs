//! 业务资源表访问辅助函数。

use chrono::Utc;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::RepositoryError;

/// 策略类型资源类型。
pub(crate) const RESOURCE_TYPE_STRATEGY_TYPE: &str = "STRATEGY_TYPE";

/// 在事务中确保指定资源存在并返回资源 ID。
pub(crate) async fn ensure_resource(
    tx: &mut Transaction<'_, Postgres>,
    resource_type: &str,
    resource_key: &str,
    parent_id: Option<Uuid>,
) -> Result<Uuid, RepositoryError> {
    if let Some(id) = find_resource_id(tx, resource_type, resource_key, parent_id).await? {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        r#"
        INSERT INTO bus_resources (
            id, resource_type, resource_key, resource_name, parent_id, description,
            created_at, updated_at
        )
        VALUES ($1, $2, $3, $3, $4, '', $5, $5)
        ON CONFLICT DO NOTHING
        "#,
    )
    .bind(id)
    .bind(resource_type)
    .bind(resource_key)
    .bind(parent_id)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    find_resource_id(tx, resource_type, resource_key, parent_id)
        .await?
        .ok_or(RepositoryError::Database(sqlx::Error::RowNotFound))
}

async fn find_resource_id(
    tx: &mut Transaction<'_, Postgres>,
    resource_type: &str,
    resource_key: &str,
    parent_id: Option<Uuid>,
) -> Result<Option<Uuid>, RepositoryError> {
    let id = sqlx::query_scalar::<_, Uuid>(
        r#"
        SELECT id
        FROM bus_resources
        WHERE resource_type = $1
          AND resource_key = $2
          AND parent_id IS NOT DISTINCT FROM $3
          AND deleted_at IS NULL
        "#,
    )
    .bind(resource_type)
    .bind(resource_key)
    .bind(parent_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(id)
}
