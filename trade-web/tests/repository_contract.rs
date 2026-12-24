//! 仓储契约测试：同一组行为断言分别覆盖内存替身与 PostgreSQL 实现。
//!
//! 内存替身默认运行；PostgreSQL 用例默认忽略，需通过 `TEST_DATABASE_URL`
//! 指向一次性测试数据库后显式执行。

mod common;

use common::{
    InMemoryBacktestRepository, InMemoryMarketRepository, InMemoryOrderRepository,
    InMemoryPositionRepository, InMemoryStrategyRepository, InMemoryStrategyTemplateRepository,
    InMemoryUserRepository,
    contract::{
        assert_backtest_repository_contract, assert_market_quote_repository_contract,
        assert_order_repository_contract, assert_position_repository_contract,
        assert_strategy_repository_contract, assert_strategy_template_repository_contract,
        assert_user_repository_contract,
    },
};
use sqlx::postgres::PgPoolOptions;
use trade_web::repository::{
    PgBacktestRepository, PgMarketQuoteRepository, PgOrderRepository, PgPositionRepository,
    PgStrategyRepository, PgStrategyTemplateRepository, PgUserRepository, migrate,
};

#[tokio::test]
async fn in_memory_market_quote_repository_contract() {
    let repository = InMemoryMarketRepository::default();
    assert_eq!(
        assert_market_quote_repository_contract(&repository)
            .await
            .len(),
        2
    );
}

#[tokio::test]
async fn in_memory_position_repository_contract() {
    let repository = InMemoryPositionRepository::default();
    assert_eq!(
        assert_position_repository_contract(&repository).await.len(),
        2
    );
}

#[tokio::test]
async fn in_memory_order_repository_contract() {
    let repository = InMemoryOrderRepository::default();
    assert_eq!(assert_order_repository_contract(&repository).await.len(), 2);
}

#[tokio::test]
async fn in_memory_strategy_repository_contract() {
    let repository = InMemoryStrategyRepository::default();
    assert_eq!(
        assert_strategy_repository_contract(&repository).await.len(),
        2
    );
}

#[tokio::test]
async fn in_memory_strategy_template_repository_contract() {
    let repository = InMemoryStrategyTemplateRepository::default();
    assert_eq!(
        assert_strategy_template_repository_contract(&repository)
            .await
            .len(),
        2
    );
}

#[tokio::test]
async fn in_memory_user_repository_contract() {
    let repository = InMemoryUserRepository::default();
    assert_eq!(assert_user_repository_contract(&repository).await.len(), 2);
}

#[tokio::test]
async fn in_memory_backtest_repository_contract() {
    let repository = InMemoryBacktestRepository::default();
    assert_eq!(
        assert_backtest_repository_contract(&repository).await.len(),
        4
    );
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
/// 验证 PostgreSQL 仓储与内存替身遵循相同的分页、更新和删除契约。
async fn postgres_repository_contract() {
    let database_url =
        std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL must be configured");
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&database_url)
        .await
        .expect("test PostgreSQL should be reachable");
    migrate(&pool).await.expect("migrations should succeed");

    let market_ids =
        assert_market_quote_repository_contract(&PgMarketQuoteRepository::new(pool.clone())).await;
    let position_ids =
        assert_position_repository_contract(&PgPositionRepository::new(pool.clone())).await;
    let order_ids = assert_order_repository_contract(&PgOrderRepository::new(pool.clone())).await;
    let strategy_ids =
        assert_strategy_repository_contract(&PgStrategyRepository::new(pool.clone())).await;
    let template_ids = assert_strategy_template_repository_contract(
        &PgStrategyTemplateRepository::new(pool.clone()),
    )
    .await;
    let user_ids = assert_user_repository_contract(&PgUserRepository::new(pool.clone())).await;
    let backtest_ids =
        assert_backtest_repository_contract(&PgBacktestRepository::new(pool.clone())).await;

    // 仓储契约只验证软删除语义，测试结束后硬删除临时数据避免污染共享测试库。
    sqlx::query("DELETE FROM bus_market_quotes WHERE id = ANY($1)")
        .bind(&market_ids)
        .execute(&pool)
        .await
        .expect("market contract rows should be removed");
    sqlx::query("DELETE FROM bus_positions WHERE id = ANY($1)")
        .bind(&position_ids)
        .execute(&pool)
        .await
        .expect("position contract rows should be removed");
    sqlx::query("DELETE FROM bus_orders WHERE id = ANY($1)")
        .bind(&order_ids)
        .execute(&pool)
        .await
        .expect("order contract rows should be removed");
    sqlx::query("DELETE FROM bus_strategy_parameters WHERE strategy_id = ANY($1)")
        .bind(&strategy_ids)
        .execute(&pool)
        .await
        .expect("strategy parameter contract rows should be removed");
    sqlx::query("DELETE FROM bus_strategies WHERE id = ANY($1)")
        .bind(&strategy_ids)
        .execute(&pool)
        .await
        .expect("strategy contract rows should be removed");
    sqlx::query("DELETE FROM bus_strategy_templates WHERE id = ANY($1)")
        .bind(&template_ids)
        .execute(&pool)
        .await
        .expect("template contract rows should be removed");
    sqlx::query("DELETE FROM bus_user_sessions WHERE user_id = ANY($1)")
        .bind(&user_ids)
        .execute(&pool)
        .await
        .expect("user session contract rows should be removed");
    sqlx::query("DELETE FROM bus_user_credentials WHERE user_id = ANY($1)")
        .bind(&user_ids)
        .execute(&pool)
        .await
        .expect("user credential contract rows should be removed");
    sqlx::query("DELETE FROM bus_users WHERE id = ANY($1)")
        .bind(&user_ids)
        .execute(&pool)
        .await
        .expect("user contract rows should be removed");
    sqlx::query("DELETE FROM bus_backtest_runs WHERE id = ANY($1)")
        .bind(&backtest_ids)
        .execute(&pool)
        .await
        .expect("backtest contract rows should be removed");
}
