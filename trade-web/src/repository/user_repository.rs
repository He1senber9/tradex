//! 用户仓储 trait 和 PostgreSQL 实现。
//!
//! SQL 统一在本模块中执行。service 只处理领域规则，不感知数据库驱动、唯一索引
//! 错误码或行解码细节。

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use sqlx::{
    FromRow, Row,
    postgres::{PgPool, PgRow},
};
use thiserror::Error;
use uuid::Uuid;

use trade_domain::models::{auth::UserSession, user::User};

#[derive(Debug, Error)]
/// 仓储层向业务层暴露的受控错误集合。
pub enum RepositoryError {
    #[error("a user with the same email already exists")]
    /// 活跃用户的邮箱与现有记录冲突。
    Conflict,

    #[error(transparent)]
    /// 数据库连接、查询或数据解码失败。
    Database(#[from] sqlx::Error),
}

/// 用户局部更新命令；`None` 字段表示保持原值。
#[derive(Debug, Clone, Default)]
pub struct UserUpdate {
    /// 新用户名称。
    pub name: Option<String>,
    /// 新规范化邮箱。
    pub email: Option<String>,
}

/// 用户数据访问抽象。
///
/// 方法返回 `BoxFuture`，使 trait 在 stable Rust 上可以安全地作为 trait object
/// 注入 `UserService`。所有查询均排除已软删除用户。
pub trait UserRepository: Send + Sync {
    /// 按偏移量返回一页活跃用户，并同时返回活跃用户总数。
    ///
    /// # Errors
    ///
    /// 查询列表或统计总数时发生数据库错误会返回 [`RepositoryError::Database`]。
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<User>, i64), RepositoryError>>;

    /// 根据 UUID 查询活跃用户；不存在或已软删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<User>, RepositoryError>>;

    /// 按规范化邮箱查询活跃用户及其密码哈希。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn find_credentials_by_email(
        &self,
        email: String,
    ) -> BoxFuture<'_, Result<Option<(User, String)>, RepositoryError>>;

    /// 插入一个用户登录会话。
    ///
    /// # Errors
    ///
    /// 数据库写入失败时返回 [`RepositoryError::Database`]。
    fn create_session(
        &self,
        session: UserSession,
    ) -> BoxFuture<'_, Result<UserSession, RepositoryError>>;

    /// 根据令牌哈希查询未过期、未撤销会话对应的用户 ID。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回 [`RepositoryError::Database`]。
    fn find_active_session_user(
        &self,
        token_hash: String,
        now: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Option<Uuid>, RepositoryError>>;

    /// 撤销指定令牌哈希对应的活跃会话。
    ///
    /// 返回 `true` 表示实际撤销了一个会话。
    ///
    /// # Errors
    ///
    /// 数据库写入失败时返回 [`RepositoryError::Database`]。
    fn revoke_session(&self, token_hash: String) -> BoxFuture<'_, Result<bool, RepositoryError>>;

    /// 插入一个新用户并返回数据库实际保存的记录。
    ///
    /// # Errors
    ///
    /// 邮箱唯一索引冲突返回 [`RepositoryError::Conflict`]；其他数据库错误返回
    /// [`RepositoryError::Database`]。
    fn create(&self, user: User) -> BoxFuture<'_, Result<User, RepositoryError>>;

    /// 在同一事务中插入注册用户及其密码凭据，并返回可公开的用户实体。
    ///
    /// 用户资料写入 `bus_users`，密码哈希写入 `bus_user_credentials`，两者通过
    /// `user_id` 一对一关联。密码哈希不进入返回的 [`User`]。
    ///
    /// # Errors
    ///
    /// 邮箱唯一索引冲突返回 [`RepositoryError::Conflict`]；其他数据库错误返回
    /// [`RepositoryError::Database`]。
    fn create_registered(
        &self,
        user: User,
        password_hash: String,
    ) -> BoxFuture<'_, Result<User, RepositoryError>>;

    /// 局部更新活跃用户；不存在或已软删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 新邮箱与现有用户冲突时返回 [`RepositoryError::Conflict`]；其他数据库错误
    /// 返回 [`RepositoryError::Database`]。
    fn update(
        &self,
        id: Uuid,
        update: UserUpdate,
    ) -> BoxFuture<'_, Result<Option<User>, RepositoryError>>;

    /// 软删除活跃用户。
    ///
    /// 返回 `true` 表示本次完成了删除；返回 `false` 表示用户不存在或已删除。
    ///
    /// # Errors
    ///
    /// 更新删除标记失败时返回 [`RepositoryError::Database`]。
    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>>;
}

#[derive(Debug, Clone)]
/// 基于 PostgreSQL 连接池的用户仓储。
pub struct PgUserRepository {
    // `PgPool` 克隆成本较低，实际请求按需获取连接。
    pool: PgPool,
}

impl PgUserRepository {
    /// 使用已有连接池创建仓储实例。
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl UserRepository for PgUserRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<User>, i64), RepositoryError>> {
        Box::pin(async move {
            // 列表查询使用稳定排序，确保相同创建时间下分页结果仍可预测。
            let rows = sqlx::query_as::<_, UserRow>(
                r#"
                SELECT id, name, email, created_at, updated_at
                FROM bus_users
                WHERE deleted_at IS NULL
                ORDER BY created_at ASC, id ASC
                LIMIT $1 OFFSET $2
                "#,
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;
            // 行承接结构仅存在于仓储层，转换为 trade-core 的领域实体返回。
            let users: Vec<User> = rows.into_iter().map(User::from).collect();

            // 总数与当前页分别查询；当前 API 以最终一致的分页统计为准。
            let total = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM bus_users WHERE deleted_at IS NULL",
            )
            .fetch_one(&self.pool)
            .await?;

            Ok((users, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<User>, RepositoryError>> {
        Box::pin(async move {
            // 软删除用户对 API 不可见，因此查询条件始终包含 `deleted_at IS NULL`。
            let row = sqlx::query_as::<_, UserRow>(
                r#"
                SELECT id, name, email, created_at, updated_at
                FROM bus_users
                WHERE id = $1 AND deleted_at IS NULL
                "#,
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

            Ok(row.map(User::from))
        })
    }

    fn find_credentials_by_email(
        &self,
        email: String,
    ) -> BoxFuture<'_, Result<Option<(User, String)>, RepositoryError>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, UserCredentialRow>(
                r#"
                SELECT u.id, u.name, u.email, u.created_at, u.updated_at, c.password_hash
                FROM bus_users AS u
                JOIN bus_user_credentials AS c ON c.user_id = u.id
                WHERE lower(u.email) = lower($1) AND u.deleted_at IS NULL
                "#,
            )
            .bind(email)
            .fetch_optional(&self.pool)
            .await?;

            Ok(row.map(|row| (User::from(row.user), row.password_hash)))
        })
    }

    fn create_session(
        &self,
        session: UserSession,
    ) -> BoxFuture<'_, Result<UserSession, RepositoryError>> {
        Box::pin(async move {
            sqlx::query(
                r#"
                INSERT INTO bus_user_sessions (
                    id, user_id, token_hash, expires_at, created_at
                )
                VALUES ($1, $2, $3, $4, $5)
                "#,
            )
            .bind(session.id)
            .bind(session.user_id)
            .bind(&session.token_hash)
            .bind(session.expires_at)
            .bind(session.created_at)
            .execute(&self.pool)
            .await?;

            Ok(session)
        })
    }

    fn find_active_session_user(
        &self,
        token_hash: String,
        now: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Option<Uuid>, RepositoryError>> {
        Box::pin(async move {
            let user_id = sqlx::query_scalar::<_, Uuid>(
                r#"
                SELECT s.user_id
                FROM bus_user_sessions AS s
                JOIN bus_users AS u ON u.id = s.user_id AND u.deleted_at IS NULL
                WHERE s.token_hash = $1
                  AND s.revoked_at IS NULL
                  AND s.expires_at > $2
                "#,
            )
            .bind(token_hash)
            .bind(now)
            .fetch_optional(&self.pool)
            .await?;

            Ok(user_id)
        })
    }

    fn revoke_session(&self, token_hash: String) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async move {
            let result = sqlx::query(
                r#"
                UPDATE bus_user_sessions
                SET revoked_at = NOW()
                WHERE token_hash = $1 AND revoked_at IS NULL
                "#,
            )
            .bind(token_hash)
            .execute(&self.pool)
            .await?;

            Ok(result.rows_affected() == 1)
        })
    }

    fn create(&self, user: User) -> BoxFuture<'_, Result<User, RepositoryError>> {
        Box::pin(async move {
            // UUID、时间和服务端规范化值均由业务层生成，SQL 只负责持久化。
            let row = sqlx::query_as::<_, UserRow>(
                r#"
                INSERT INTO bus_users (id, name, email, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5)
                RETURNING id, name, email, created_at, updated_at
                "#,
            )
            .bind(user.id)
            .bind(user.name)
            .bind(user.email)
            .bind(user.created_at)
            .bind(user.updated_at)
            .fetch_one(&self.pool)
            .await
            .map_err(map_database_error)?;

            Ok(User::from(row))
        })
    }

    fn create_registered(
        &self,
        user: User,
        password_hash: String,
    ) -> BoxFuture<'_, Result<User, RepositoryError>> {
        Box::pin(async move {
            // 用户资料和凭据必须在同一事务中成功或回滚，避免产生半注册状态。
            let mut transaction = self.pool.begin().await?;

            let row = sqlx::query_as::<_, UserRow>(
                r#"
                INSERT INTO bus_users (id, name, email, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5)
                RETURNING id, name, email, created_at, updated_at
                "#,
            )
            .bind(user.id)
            .bind(user.name)
            .bind(user.email)
            .bind(user.created_at)
            .bind(user.updated_at)
            .fetch_one(&mut *transaction)
            .await
            .map_err(map_database_error)?;
            // 后续插入凭据需要用户 id 和时间字段，先转换为领域实体。
            let result = User::from(row);

            sqlx::query(
                r#"
                INSERT INTO bus_user_credentials (
                    id,
                    user_id,
                    password_hash,
                    password_changed_at,
                    created_at,
                    updated_at
                )
                VALUES ($1, $2, $3, $4, $5, $6)
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(result.id)
            .bind(password_hash)
            .bind(result.created_at)
            .bind(result.created_at)
            .bind(result.updated_at)
            .execute(&mut *transaction)
            .await?;

            transaction.commit().await?;
            Ok(result)
        })
    }

    fn update(
        &self,
        id: Uuid,
        update: UserUpdate,
    ) -> BoxFuture<'_, Result<Option<User>, RepositoryError>> {
        let UserUpdate { name, email } = update;
        Box::pin(async move {
            // COALESCE 实现局部更新：绑定值为 NULL 时沿用数据库中的原字段。
            let row = sqlx::query_as::<_, UserRow>(
                r#"
                UPDATE bus_users
                SET name = COALESCE($2, name),
                    email = COALESCE($3, email),
                    updated_at = NOW()
                WHERE id = $1 AND deleted_at IS NULL
                RETURNING id, name, email, created_at, updated_at
                "#,
            )
            .bind(id)
            .bind(name)
            .bind(email)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_database_error)?;

            Ok(row.map(User::from))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async move {
            // 用户数据采用软删除，保留审计和潜在恢复能力。
            let result = sqlx::query(
                r#"
                UPDATE bus_users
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
///
/// `User` 定义在 `trade-core`，本 crate 不能为外部类型实现外部 trait `FromRow`，
/// 因此仓储层用本地行结构承接数据库解码，再转换为领域实体返回。
struct UserRow {
    id: Uuid,
    name: String,
    email: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl FromRow<'_, PgRow> for UserRow {
    fn from_row(row: &PgRow) -> Result<Self, sqlx::Error> {
        // 手动映射数据库列，避免领域实体为了 ORM 派生而耦合数据库属性。
        Ok(Self {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            email: row.try_get("email")?,
            created_at: row.try_get::<DateTime<Utc>, _>("created_at")?,
            updated_at: row.try_get::<DateTime<Utc>, _>("updated_at")?,
        })
    }
}

impl From<UserRow> for User {
    fn from(row: UserRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            email: row.email,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// 登录凭据查询的行结构。
struct UserCredentialRow {
    user: UserRow,
    password_hash: String,
}

impl FromRow<'_, PgRow> for UserCredentialRow {
    fn from_row(row: &PgRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            user: UserRow::from_row(row)?,
            password_hash: row.try_get("password_hash")?,
        })
    }
}

pub(crate) fn map_database_error(error: sqlx::Error) -> RepositoryError {
    // PostgreSQL SQLSTATE 23505 表示唯一约束冲突。当前只用于用户邮箱唯一索引。
    if let sqlx::Error::Database(database_error) = &error
        && database_error.code().as_deref() == Some("23505")
    {
        return RepositoryError::Conflict;
    }

    RepositoryError::Database(error)
}

/// 执行编译进二进制的数据库迁移。
///
/// # Errors
///
/// 数据库不可达、已有迁移不匹配或 SQL 执行失败时返回迁移错误。
pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}
