//! 存活探针和数据库就绪探针。
//!
//! 存活探针只表示进程能够响应 HTTP；就绪探针还必须验证数据库连接可用。两类
//! 探针分开后，编排系统不会因为短暂数据库故障反复重启仍然健康的进程。

use futures::future::BoxFuture;
use sqlx::PgPool;

/// 可注入的就绪检查抽象。
///
/// 生产环境使用 [`PgReadinessCheck`]，测试可注入内存实现，从而不依赖真实数据库。
pub trait ReadinessCheck: Send + Sync {
    /// 检查依赖资源是否可用。
    ///
    /// 返回错误文本只用于服务端日志，不会直接发送给探针调用方。
    fn check(&self) -> BoxFuture<'_, Result<(), String>>;
}

/// 使用 `SELECT 1` 检查 PostgreSQL 连接池的可用性。
#[derive(Debug, Clone)]
pub struct PgReadinessCheck {
    pool: PgPool,
}

impl PgReadinessCheck {
    /// 使用现有连接池创建就绪检查器。
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl ReadinessCheck for PgReadinessCheck {
    fn check(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            // 查询不依赖业务表结构，可直接验证连接池能否获得有效连接。
            sqlx::query_scalar::<_, i32>("SELECT 1")
                .fetch_one(&self.pool)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string())
        })
    }
}
