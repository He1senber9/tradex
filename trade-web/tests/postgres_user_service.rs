//! PostgreSQL 仓储和迁移的真实数据库集成测试。
//!
//! 该测试默认忽略，避免普通测试意外连接或清理非测试数据库。运行时必须通过
//! `TEST_DATABASE_URL` 指向可丢弃的 PostgreSQL 数据库。

use std::sync::Arc;

use rust_decimal::Decimal;
use sqlx::postgres::PgPoolOptions;
use trade_web::{
    error::AppError,
    models::{
        market::CreateMarketQuoteRequest,
        order::{CreateOrderRequest, OrderSide, OrderStatus, UpdateOrderRequest},
        position::CreatePositionRequest,
        user::RegisterUserRequest,
    },
    repository::{
        PgMarketQuoteRepository, PgOrderRepository, PgPositionRepository, PgUserRepository, migrate,
    },
    services::{AuthService, MarketQuoteService, OrderService, PositionService, UserService},
};
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
/// 验证真实 PostgreSQL 上的迁移、创建、读取和软删除流程。
async fn postgres_service_round_trip() {
    // 不提供默认连接串，防止误连本地或生产数据库。
    let database_url =
        std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL must be configured");
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&database_url)
        .await
        .expect("test PostgreSQL should be reachable");
    // 先执行嵌入式迁移，同时验证迁移文件能够被 SQLx 正常应用。
    migrate(&pool).await.expect("migrations should succeed");

    // 除 SQLx 自有迁移记录表外，业务表必须使用 bus_ 或 sys_ 前缀。
    let table_names: Vec<String> = sqlx::query_scalar(
        r#"
        SELECT table_name
        FROM information_schema.tables
        WHERE table_schema = 'public'
          AND table_type = 'BASE TABLE'
          AND table_name <> '_sqlx_migrations'
        "#,
    )
    .fetch_all(&pool)
    .await
    .expect("table names should be readable");
    assert!(
        table_names
            .iter()
            .all(|name| name.starts_with("bus_") || name.starts_with("sys_")),
        "unexpected table names: {table_names:?}"
    );

    // 每张应用表都必须拥有自己的 `id` 主键。
    let tables_without_id_primary_key: Vec<String> = sqlx::query_scalar(
        r#"
        SELECT t.table_name
        FROM information_schema.tables AS t
        WHERE t.table_schema = 'public'
          AND t.table_type = 'BASE TABLE'
          AND t.table_name <> '_sqlx_migrations'
          AND NOT EXISTS (
              SELECT 1
              FROM information_schema.table_constraints AS tc
              JOIN information_schema.key_column_usage AS kcu
                ON tc.constraint_name = kcu.constraint_name
               AND tc.constraint_schema = kcu.constraint_schema
               AND tc.table_schema = kcu.table_schema
               AND tc.table_name = kcu.table_name
              WHERE tc.table_schema = t.table_schema
                AND tc.table_name = t.table_name
                AND tc.constraint_type = 'PRIMARY KEY'
                AND kcu.column_name = 'id'
          )
        "#,
    )
    .fetch_all(&pool)
    .await
    .expect("primary key metadata should be readable");
    assert!(
        tables_without_id_primary_key.is_empty(),
        "tables without id primary key: {tables_without_id_primary_key:?}"
    );

    // 当前项目约定不使用数据库外键，关联完整性由应用事务维护。
    let foreign_key_count: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM information_schema.table_constraints
        WHERE table_schema = 'public'
          AND constraint_type = 'FOREIGN KEY'
        "#,
    )
    .fetch_one(&pool)
    .await
    .expect("foreign key metadata should be readable");
    assert_eq!(foreign_key_count, 0);

    let password_column_exists: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1
            FROM information_schema.columns
            WHERE table_schema = 'public'
              AND table_name = 'bus_users'
              AND column_name = 'password_hash'
        )
        "#,
    )
    .fetch_one(&pool)
    .await
    .expect("bus_users columns should be readable");
    assert!(!password_column_exists);

    // 保留一个连接池克隆，测试结束后用于硬删除临时数据。
    let user_repository = Arc::new(PgUserRepository::new(pool.clone()));
    let service = UserService::new(user_repository.clone());
    let auth_service = AuthService::new(user_repository);
    // 唯一邮箱避免并发测试或历史数据发生唯一索引冲突。
    let email = format!("integration-{}@example.com", Uuid::new_v4());
    let created = service
        .register(RegisterUserRequest {
            name: "Integration User".to_owned(),
            email: email.clone(),
            password: "integration-test-password".to_owned(),
        })
        .await
        .expect("user should be created");

    // 凭据使用自己的主键，通过独立 user_id 与用户关联。
    let (credential_id, stored_hash): (Uuid, String) =
        sqlx::query_as("SELECT id, password_hash FROM bus_user_credentials WHERE user_id = $1")
            .bind(created.id)
            .fetch_one(&pool)
            .await
            .expect("credentials should be persisted");
    assert_ne!(credential_id, Uuid::nil());
    assert!(
        stored_hash.starts_with("$argon2id$"),
        "password hash must use Argon2id"
    );

    let fetched = service
        .get(created.id)
        .await
        .expect("created user should be readable");
    assert_eq!(fetched.email, email);

    let login = auth_service
        .login(trade_web::models::auth::LoginRequest {
            email: email.clone(),
            password: "integration-test-password".to_owned(),
        })
        .await
        .expect("login should succeed");
    assert_eq!(
        auth_service
            .authenticate(&login.token)
            .await
            .expect("session should authenticate"),
        created.id
    );
    auth_service
        .logout(&login.token)
        .await
        .expect("logout should succeed");
    assert!(auth_service.authenticate(&login.token).await.is_err());

    // API 删除是软删除，因此随后读取应返回领域层 NotFound。
    service
        .delete(created.id)
        .await
        .expect("user should be deleted");
    assert!(matches!(
        service.get(created.id).await,
        Err(AppError::UserNotFound)
    ));

    // 没有数据库外键时，由应用显式清理关联会话、凭据和用户，避免遗留测试数据。
    sqlx::query("DELETE FROM bus_user_sessions WHERE user_id = $1")
        .bind(created.id)
        .execute(&pool)
        .await
        .expect("integration sessions should be removed");
    sqlx::query("DELETE FROM bus_user_credentials WHERE user_id = $1")
        .bind(created.id)
        .execute(&pool)
        .await
        .expect("integration credentials should be removed");
    sqlx::query("DELETE FROM bus_users WHERE id = $1")
        .bind(created.id)
        .execute(&pool)
        .await
        .expect("integration test data should be removed");

    // 验证显式清理没有遗留孤立凭据。
    let credential_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM bus_user_credentials WHERE user_id = $1")
            .bind(created.id)
            .fetch_one(&pool)
            .await
            .expect("credential count should be readable");
    assert_eq!(credential_count, 0);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
/// 验证真实 PostgreSQL 上的行情与持仓 SQL 往返流程。
async fn postgres_market_and_position_round_trip() {
    let database_url =
        std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL must be configured");
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&database_url)
        .await
        .expect("test PostgreSQL should be reachable");
    migrate(&pool).await.expect("migrations should succeed");

    let user_repository = Arc::new(PgUserRepository::new(pool.clone()));
    let user_service = UserService::new(user_repository.clone());
    let market_repository = Arc::new(PgMarketQuoteRepository::new(pool.clone()));
    let market_service = MarketQuoteService::new(market_repository.clone());
    let position_service = PositionService::new(
        Arc::new(PgPositionRepository::new(pool.clone())),
        user_repository.clone(),
        market_repository,
    );
    let order_service = OrderService::new(
        Arc::new(PgOrderRepository::new(pool.clone())),
        user_repository,
    );

    let email = format!("integration-market-{}@example.com", Uuid::new_v4());
    let user = user_service
        .register(RegisterUserRequest {
            name: "Integration Trader".to_owned(),
            email,
            password: "integration-test-password".to_owned(),
        })
        .await
        .expect("user should be created");

    let symbol: String = format!("T{}", Uuid::new_v4().simple())
        .to_ascii_uppercase()
        .chars()
        .take(20)
        .collect();
    let quote = market_service
        .create(CreateMarketQuoteRequest {
            symbol: symbol.clone(),
            name: "Integration Quote".to_owned(),
            price: Decimal::new(18912, 2),
            change_percent: Decimal::new(125, 2),
        })
        .await
        .expect("market quote should be created");
    assert_eq!(quote.symbol, symbol);

    let position = position_service
        .create(CreatePositionRequest {
            user_id: user.id,
            symbol: symbol.clone(),
            quantity: 10,
            avg_cost: Decimal::new(18025, 2),
        })
        .await
        .expect("position should be created");
    assert_eq!(position.user_id, user.id);
    assert_eq!(position.avg_cost, Decimal::new(18025, 2));
    assert_eq!(position.market_price, Some(Decimal::new(18912, 2)));
    assert_eq!(position.market_value, Some(Decimal::new(189120, 2)));

    market_service
        .delete(quote.id)
        .await
        .expect("market quote should be deleted");
    assert!(market_service.get(quote.id).await.is_err());

    position_service
        .delete(position.id)
        .await
        .expect("position should be deleted");
    assert!(position_service.get(position.id).await.is_err());

    let order = order_service
        .create(CreateOrderRequest {
            user_id: user.id,
            symbol,
            side: OrderSide::Buy,
            quantity: 5,
            price: Decimal::new(18912, 2),
        })
        .await
        .expect("order should be created");
    assert_eq!(order.status, OrderStatus::Pending);
    let filled = order_service
        .update_status(
            order.id,
            UpdateOrderRequest {
                status: OrderStatus::Filled,
            },
        )
        .await
        .expect("order should transition");
    assert_eq!(filled.status, OrderStatus::Filled);
    assert!(
        order_service
            .update_status(
                order.id,
                UpdateOrderRequest {
                    status: OrderStatus::Cancelled,
                },
            )
            .await
            .is_err()
    );
    order_service
        .delete(order.id)
        .await
        .expect("order should be deleted");
    assert!(order_service.get(order.id).await.is_err());

    // 清理测试数据，忽略已经软删除的持仓、委托和凭据。
    sqlx::query("DELETE FROM bus_orders WHERE id = $1")
        .bind(order.id)
        .execute(&pool)
        .await
        .expect("integration order should be removed");
    sqlx::query("DELETE FROM bus_positions WHERE id = $1")
        .bind(position.id)
        .execute(&pool)
        .await
        .expect("integration position should be removed");
    sqlx::query("DELETE FROM bus_user_credentials WHERE user_id = $1")
        .bind(user.id)
        .execute(&pool)
        .await
        .expect("integration credentials should be removed");
    sqlx::query("DELETE FROM bus_users WHERE id = $1")
        .bind(user.id)
        .execute(&pool)
        .await
        .expect("integration user should be removed");
}
