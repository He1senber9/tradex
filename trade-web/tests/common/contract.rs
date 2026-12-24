//! 仓储契约测试用例。
//!
//! 同一组断言同时驱动内存替身与 PostgreSQL 实现，确保两者的分页排序、
//! 冲突映射、局部更新和删除语义保持一致。

use chrono::{Duration, Utc};
use rust_decimal::Decimal;
use serde_json::json;
use uuid::Uuid;

use trade_web::{
    models::{
        auth::UserSession,
        backtest::BacktestRun,
        market::MarketQuote,
        order::{Order, OrderSide, OrderStatus},
        position::Position,
        strategy::Strategy,
        strategy_template::StrategyTemplate,
        user::User,
    },
    repository::{
        BacktestRepository, MarketQuoteRepository, MarketQuoteUpdate, OrderRepository,
        OrderStatusUpdate, PositionRepository, PositionUpdate, RepositoryError, StrategyRepository,
        StrategyTemplateRepository, StrategyTemplateUpdate, StrategyUpdate, UserRepository,
        UserUpdate,
    },
};

fn unique_suffix() -> String {
    Uuid::new_v4().simple().to_string()
}

fn market_quote(id: Uuid, symbol: String, name: &str, price: Decimal) -> MarketQuote {
    let now = Utc::now();
    MarketQuote {
        id,
        symbol,
        name: name.to_owned(),
        price,
        change_percent: Decimal::new(125, 2),
        created_at: now,
        updated_at: now,
    }
}

fn position(id: Uuid, user_id: Uuid, symbol: String, quantity: i64) -> Position {
    let now = Utc::now();
    Position {
        id,
        user_id,
        symbol,
        quantity,
        avg_cost: Decimal::new(18025, 2),
        created_at: now,
        updated_at: now,
    }
}

fn order(id: Uuid, user_id: Uuid, symbol: String) -> Order {
    let now = Utc::now();
    Order {
        id,
        user_id,
        symbol,
        side: OrderSide::Buy,
        quantity: 5,
        price: Decimal::new(18912, 2),
        status: OrderStatus::Pending,
        created_at: now,
        updated_at: now,
    }
}

fn strategy(id: Uuid, name: String, strategy_type: &str) -> Strategy {
    let now = Utc::now();
    Strategy {
        id,
        name,
        strategy_type: strategy_type.to_owned(),
        symbol: "BTC/USDT".to_owned(),
        parameters: json!({ "fast": 5, "slow": 20 }),
        created_at: now,
        updated_at: now,
    }
}

fn strategy_template(id: Uuid, name: String, strategy_type: &str) -> StrategyTemplate {
    let now = Utc::now();
    StrategyTemplate {
        id,
        name,
        strategy_type: strategy_type.to_owned(),
        default_parameters: json!({ "fast": 5, "slow": 20 }),
        created_at: now,
        updated_at: now,
    }
}

fn user(id: Uuid, email: String) -> User {
    let now = Utc::now();
    User {
        id,
        name: "Contract User".to_owned(),
        email,
        created_at: now,
        updated_at: now,
    }
}

/// 验证行情报价仓储的增删改查、唯一约束与分页契约。
///
/// 返回创建过的全部记录 ID，供 PostgreSQL 测试做硬删除清理。
pub async fn assert_market_quote_repository_contract(
    repository: &dyn MarketQuoteRepository,
) -> Vec<Uuid> {
    let suffix = unique_suffix();
    let symbol_one = format!("C{}", &suffix[..10]).to_ascii_uppercase();
    let symbol_two = format!("D{}", &suffix[..10]).to_ascii_uppercase();
    let first = market_quote(
        Uuid::new_v4(),
        symbol_one.clone(),
        "Contract Quote One",
        Decimal::new(12345, 2),
    );
    let second = market_quote(
        Uuid::new_v4(),
        symbol_two.clone(),
        "Contract Quote Two",
        Decimal::new(23456, 2),
    );

    let created = repository
        .create(first.clone())
        .await
        .expect("market quote should be created");
    assert_eq!(created.id, first.id);
    assert_eq!(created.symbol, symbol_one);
    assert_eq!(created.price, first.price);

    assert!(matches!(
        repository.create(first.clone()).await,
        Err(RepositoryError::Conflict)
    ));

    let loaded = repository
        .find_by_id(first.id)
        .await
        .expect("market quote lookup should succeed")
        .expect("created market quote should exist");
    assert_eq!(loaded.symbol, first.symbol);
    assert_eq!(loaded.price, first.price);

    let created_second = repository
        .create(second.clone())
        .await
        .expect("second market quote should be created");
    assert_eq!(created_second.id, second.id);

    let by_symbols = repository
        .find_by_symbols(&[symbol_one.clone(), format!("MISSING-{suffix}"), symbol_two])
        .await
        .expect("batch symbol lookup should succeed");
    assert_eq!(by_symbols.len(), 2);
    assert!(by_symbols.iter().any(|quote| quote.id == first.id));
    assert!(by_symbols.iter().any(|quote| quote.id == second.id));

    let updated = repository
        .update(
            first.id,
            MarketQuoteUpdate {
                name: Some("Updated Quote".to_owned()),
                price: Some(Decimal::new(99999, 2)),
                change_percent: None,
            },
        )
        .await
        .expect("market quote update should succeed")
        .expect("updated market quote should exist");
    assert_eq!(updated.name, "Updated Quote");
    assert_eq!(updated.price, Decimal::new(99999, 2));
    assert_eq!(updated.change_percent, first.change_percent);
    assert_eq!(updated.symbol, first.symbol);

    let (all, total) = repository
        .list(10_000, 0)
        .await
        .expect("market quote list should succeed");
    assert!(total >= 2);
    assert!(all.windows(2).all(|pair| pair[0].symbol <= pair[1].symbol));
    let index = all
        .iter()
        .position(|quote| quote.id == first.id)
        .expect("created quote should appear in list");
    let (page, page_total) = repository
        .list(1, i64::try_from(index).expect("index should fit in i64"))
        .await
        .expect("market quote page should succeed");
    assert_eq!(page_total, total);
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, first.id);

    assert!(
        repository
            .delete(first.id)
            .await
            .expect("delete should work")
    );
    assert!(
        !repository
            .delete(first.id)
            .await
            .expect("second delete should work")
    );
    assert!(
        repository
            .find_by_id(first.id)
            .await
            .expect("lookup should work")
            .is_none()
    );
    assert!(
        repository
            .update(
                first.id,
                MarketQuoteUpdate {
                    name: Some("Missing".to_owned()),
                    ..MarketQuoteUpdate::default()
                },
            )
            .await
            .expect("update should work")
            .is_none()
    );
    assert!(
        repository
            .delete(second.id)
            .await
            .expect("delete should work")
    );

    vec![first.id, second.id]
}

/// 验证持仓仓储的用户过滤、冲突、局部更新与软删除契约。
///
/// 返回创建过的全部记录 ID，供 PostgreSQL 测试做硬删除清理。
pub async fn assert_position_repository_contract(repository: &dyn PositionRepository) -> Vec<Uuid> {
    let suffix = unique_suffix();
    let symbol = format!("P{}", &suffix[..10]).to_ascii_uppercase();
    let user_one = Uuid::new_v4();
    let user_two = Uuid::new_v4();
    let first = position(Uuid::new_v4(), user_one, symbol.clone(), 10);
    let second = position(Uuid::new_v4(), user_two, symbol.clone(), 7);

    let created = repository
        .create(first.clone())
        .await
        .expect("position should be created");
    assert_eq!(created.id, first.id);
    assert_eq!(created.user_id, user_one);
    assert_eq!(created.quantity, 10);

    assert!(matches!(
        repository.create(first.clone()).await,
        Err(RepositoryError::Conflict)
    ));

    let loaded = repository
        .find_by_id(first.id)
        .await
        .expect("position lookup should succeed")
        .expect("created position should exist");
    assert_eq!(loaded.symbol, symbol);
    assert_eq!(loaded.avg_cost, first.avg_cost);

    repository
        .create(second.clone())
        .await
        .expect("same symbol for another user should be allowed");

    let (user_page, user_total) = repository
        .list(10, 0, Some(user_one))
        .await
        .expect("position list should succeed");
    assert_eq!(user_total, 1);
    assert_eq!(user_page.len(), 1);
    assert_eq!(user_page[0].id, first.id);

    let (all, total) = repository
        .list(10_000, 0, None)
        .await
        .expect("unfiltered position list should succeed");
    assert!(total >= 2);
    let index = all
        .iter()
        .position(|item| item.id == first.id)
        .expect("created position should appear in list");
    let (page, page_total) = repository
        .list(
            1,
            i64::try_from(index).expect("index should fit in i64"),
            None,
        )
        .await
        .expect("position page should succeed");
    assert_eq!(page_total, total);
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, first.id);

    let updated = repository
        .update(
            first.id,
            PositionUpdate {
                quantity: Some(15),
                avg_cost: Some(Decimal::new(19000, 2)),
            },
        )
        .await
        .expect("position update should succeed")
        .expect("updated position should exist");
    assert_eq!(updated.quantity, 15);
    assert_eq!(updated.avg_cost, Decimal::new(19000, 2));
    assert_eq!(updated.user_id, user_one);

    assert!(
        repository
            .delete(first.id)
            .await
            .expect("delete should work")
    );
    assert!(
        !repository
            .delete(first.id)
            .await
            .expect("second delete should work")
    );
    assert!(
        repository
            .find_by_id(first.id)
            .await
            .expect("lookup should work")
            .is_none()
    );
    let (empty, empty_total) = repository
        .list(10, 0, Some(user_one))
        .await
        .expect("position list should succeed");
    assert_eq!(empty_total, 0);
    assert!(empty.is_empty());
    assert!(
        repository
            .update(
                first.id,
                PositionUpdate {
                    quantity: Some(1),
                    avg_cost: None,
                },
            )
            .await
            .expect("update should work")
            .is_none()
    );
    assert!(
        repository
            .delete(second.id)
            .await
            .expect("delete should work")
    );

    vec![first.id, second.id]
}

/// 验证委托单仓储的用户与状态过滤、状态更新和删除契约。
///
/// 返回创建过的全部记录 ID，供 PostgreSQL 测试做硬删除清理。
pub async fn assert_order_repository_contract(repository: &dyn OrderRepository) -> Vec<Uuid> {
    let suffix = unique_suffix();
    let symbol = format!("O{}", &suffix[..10]).to_ascii_uppercase();
    let user_id = Uuid::new_v4();
    let first = order(Uuid::new_v4(), user_id, symbol.clone());
    let second = order(Uuid::new_v4(), user_id, symbol);

    repository
        .create(first.clone())
        .await
        .expect("order should be created");
    let created = repository
        .create(second.clone())
        .await
        .expect("second order should be created");
    assert_eq!(created.id, second.id);
    assert_eq!(created.status, OrderStatus::Pending);

    let loaded = repository
        .find_by_id(first.id)
        .await
        .expect("order lookup should succeed")
        .expect("created order should exist");
    assert_eq!(loaded.symbol, first.symbol);
    assert_eq!(loaded.side, OrderSide::Buy);

    let updated = repository
        .update_status(
            first.id,
            OrderStatusUpdate {
                status: OrderStatus::Filled,
            },
        )
        .await
        .expect("order update should succeed")
        .expect("updated order should exist");
    assert_eq!(updated.status, OrderStatus::Filled);
    assert_eq!(updated.quantity, first.quantity);

    let (filled, filled_total) = repository
        .list(10, 0, Some(user_id), Some("filled".to_owned()))
        .await
        .expect("order list should succeed");
    assert_eq!(filled_total, 1);
    assert_eq!(filled.len(), 1);
    assert_eq!(filled[0].id, first.id);

    let (pending, pending_total) = repository
        .list(10, 0, Some(user_id), Some("pending".to_owned()))
        .await
        .expect("order list should succeed");
    assert_eq!(pending_total, 1);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, second.id);

    let (all, total) = repository
        .list(10, 0, Some(user_id), None)
        .await
        .expect("order list should succeed");
    assert_eq!(total, 2);
    assert_eq!(all.len(), 2);
    let (second_page, second_total) = repository
        .list(1, 1, Some(user_id), None)
        .await
        .expect("order page should succeed");
    assert_eq!(second_total, 2);
    assert_eq!(second_page.len(), 1);
    assert_eq!(second_page[0].id, all[1].id);

    assert!(
        repository
            .delete(first.id)
            .await
            .expect("delete should work")
    );
    assert!(
        !repository
            .delete(first.id)
            .await
            .expect("second delete should work")
    );
    assert!(
        repository
            .find_by_id(first.id)
            .await
            .expect("lookup should work")
            .is_none()
    );
    assert!(
        repository
            .update_status(
                first.id,
                OrderStatusUpdate {
                    status: OrderStatus::Cancelled,
                },
            )
            .await
            .expect("update should work")
            .is_none()
    );
    assert!(
        repository
            .delete(second.id)
            .await
            .expect("delete should work")
    );

    vec![first.id, second.id]
}

/// 验证策略配置仓储的名称冲突、参数替换、更新与删除契约。
///
/// 返回创建过的全部记录 ID，供 PostgreSQL 测试做硬删除清理。
pub async fn assert_strategy_repository_contract(repository: &dyn StrategyRepository) -> Vec<Uuid> {
    let suffix = unique_suffix();
    let name_one = format!("Contract Strategy {suffix}");
    let name_two = format!("Contract Strategy Other {suffix}");
    let first = strategy(Uuid::new_v4(), name_one.clone(), "GRID");
    let second = strategy(Uuid::new_v4(), name_two.clone(), "GRID");

    let created = repository
        .create(first.clone())
        .await
        .expect("strategy should be created");
    assert_eq!(created.id, first.id);
    assert_eq!(created.parameters, first.parameters);

    let mut duplicate = first.clone();
    duplicate.id = Uuid::new_v4();
    duplicate.name = name_one.to_uppercase();
    assert!(matches!(
        repository.create(duplicate).await,
        Err(RepositoryError::Conflict)
    ));

    let loaded = repository
        .find_by_id(first.id)
        .await
        .expect("strategy lookup should succeed")
        .expect("created strategy should exist");
    assert_eq!(loaded.name, name_one);
    assert_eq!(loaded.parameters, json!({ "fast": 5, "slow": 20 }));

    repository
        .create(second.clone())
        .await
        .expect("second strategy should be created");

    let updated = repository
        .update(
            first.id,
            StrategyUpdate {
                name: Some(format!("Contract Strategy Updated {suffix}")),
                strategy_type: Some("MA_CROSS".to_owned()),
                symbol: Some("ETH/USDT".to_owned()),
                parameters: Some(json!({ "fast": 10, "slow": 30 })),
            },
        )
        .await
        .expect("strategy update should succeed")
        .expect("updated strategy should exist");
    assert_eq!(updated.name, format!("Contract Strategy Updated {suffix}"));
    assert_eq!(updated.strategy_type, "MA_CROSS");
    assert_eq!(updated.symbol, "ETH/USDT");
    assert_eq!(updated.parameters, json!({ "fast": 10, "slow": 30 }));

    assert!(matches!(
        repository
            .update(
                first.id,
                StrategyUpdate {
                    name: Some(name_two.to_uppercase()),
                    ..StrategyUpdate::default()
                },
            )
            .await,
        Err(RepositoryError::Conflict)
    ));

    let (all, total) = repository
        .list(10_000, 0)
        .await
        .expect("strategy list should succeed");
    assert!(total >= 2);
    let index = all
        .iter()
        .position(|item| item.id == first.id)
        .expect("created strategy should appear in list");
    let (page, page_total) = repository
        .list(1, i64::try_from(index).expect("index should fit in i64"))
        .await
        .expect("strategy page should succeed");
    assert_eq!(page_total, total);
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, first.id);

    assert!(
        repository
            .delete(first.id)
            .await
            .expect("delete should work")
    );
    assert!(
        !repository
            .delete(first.id)
            .await
            .expect("second delete should work")
    );
    assert!(
        repository
            .find_by_id(first.id)
            .await
            .expect("lookup should work")
            .is_none()
    );
    assert!(
        repository
            .update(
                first.id,
                StrategyUpdate {
                    name: Some("Missing".to_owned()),
                    ..StrategyUpdate::default()
                },
            )
            .await
            .expect("update should work")
            .is_none()
    );
    assert!(
        repository
            .delete(second.id)
            .await
            .expect("delete should work")
    );

    vec![first.id, second.id]
}

/// 验证策略模板仓储的名称冲突、参数更新与删除契约。
///
/// 返回创建过的全部记录 ID，供 PostgreSQL 测试做硬删除清理。
pub async fn assert_strategy_template_repository_contract(
    repository: &dyn StrategyTemplateRepository,
) -> Vec<Uuid> {
    let suffix = unique_suffix();
    let name_one = format!("Contract Template {suffix}");
    let name_two = format!("Contract Template Other {suffix}");
    let first = strategy_template(Uuid::new_v4(), name_one.clone(), "GRID");
    let second = strategy_template(Uuid::new_v4(), name_two.clone(), "GRID");

    let created = repository
        .create(first.clone())
        .await
        .expect("template should be created");
    assert_eq!(created.id, first.id);
    assert_eq!(created.default_parameters, first.default_parameters);

    let mut duplicate = first.clone();
    duplicate.id = Uuid::new_v4();
    duplicate.name = name_one.to_uppercase();
    assert!(matches!(
        repository.create(duplicate).await,
        Err(RepositoryError::Conflict)
    ));

    let loaded = repository
        .find_by_id(first.id)
        .await
        .expect("template lookup should succeed")
        .expect("created template should exist");
    assert_eq!(loaded.name, name_one);

    repository
        .create(second.clone())
        .await
        .expect("second template should be created");

    let updated = repository
        .update(
            first.id,
            StrategyTemplateUpdate {
                name: Some(format!("Contract Template Updated {suffix}")),
                strategy_type: Some("MA_CROSS".to_owned()),
                default_parameters: Some(r#"{"fast":10,"slow":30}"#.to_owned()),
            },
        )
        .await
        .expect("template update should succeed")
        .expect("updated template should exist");
    assert_eq!(updated.name, format!("Contract Template Updated {suffix}"));
    assert_eq!(updated.strategy_type, "MA_CROSS");
    assert_eq!(
        updated.default_parameters,
        json!({ "fast": 10, "slow": 30 })
    );

    assert!(matches!(
        repository
            .update(
                first.id,
                StrategyTemplateUpdate {
                    name: Some(name_two.to_uppercase()),
                    ..StrategyTemplateUpdate::default()
                },
            )
            .await,
        Err(RepositoryError::Conflict)
    ));

    let (all, total) = repository
        .list(10_000, 0)
        .await
        .expect("template list should succeed");
    assert!(total >= 2);
    let index = all
        .iter()
        .position(|item| item.id == first.id)
        .expect("created template should appear in list");
    let (page, page_total) = repository
        .list(1, i64::try_from(index).expect("index should fit in i64"))
        .await
        .expect("template page should succeed");
    assert_eq!(page_total, total);
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, first.id);

    assert!(
        repository
            .delete(first.id)
            .await
            .expect("delete should work")
    );
    assert!(
        !repository
            .delete(first.id)
            .await
            .expect("second delete should work")
    );
    assert!(
        repository
            .find_by_id(first.id)
            .await
            .expect("lookup should work")
            .is_none()
    );
    assert!(
        repository
            .update(
                first.id,
                StrategyTemplateUpdate {
                    name: Some("Missing".to_owned()),
                    ..StrategyTemplateUpdate::default()
                },
            )
            .await
            .expect("update should work")
            .is_none()
    );
    assert!(
        repository
            .delete(second.id)
            .await
            .expect("delete should work")
    );

    vec![first.id, second.id]
}

/// 验证用户仓储的凭据、会话、更新与软删除契约。
///
/// 返回创建过的全部用户 ID，供 PostgreSQL 测试做硬删除清理。
pub async fn assert_user_repository_contract(repository: &dyn UserRepository) -> Vec<Uuid> {
    let suffix = unique_suffix();
    let email = format!("contract-{suffix}@example.com");
    let other_email = format!("contract-other-{suffix}@example.com");
    let first = user(Uuid::new_v4(), email.clone());
    let second = user(Uuid::new_v4(), other_email.clone());
    let password_hash = "$argon2id$contract-hash".to_owned();

    let created = repository
        .create_registered(first.clone(), password_hash.clone())
        .await
        .expect("registered user should be created");
    assert_eq!(created.id, first.id);
    assert_eq!(created.email, email);

    assert!(matches!(
        repository
            .create_registered(
                {
                    let mut duplicate = first.clone();
                    duplicate.id = Uuid::new_v4();
                    duplicate.email = email.to_uppercase();
                    duplicate
                },
                password_hash.clone()
            )
            .await,
        Err(RepositoryError::Conflict)
    ));

    let (loaded, loaded_hash) = repository
        .find_credentials_by_email(email.clone())
        .await
        .expect("credential lookup should succeed")
        .expect("created credentials should exist");
    assert_eq!(loaded.id, first.id);
    assert_eq!(loaded_hash, password_hash);

    repository
        .create_registered(second.clone(), "$argon2id$other-hash".to_owned())
        .await
        .expect("second user should be created");

    let updated = repository
        .update(
            first.id,
            UserUpdate {
                name: Some("Updated Contract User".to_owned()),
                email: None,
            },
        )
        .await
        .expect("user update should succeed")
        .expect("updated user should exist");
    assert_eq!(updated.name, "Updated Contract User");
    assert_eq!(updated.email, email);

    assert!(matches!(
        repository
            .update(
                first.id,
                UserUpdate {
                    name: None,
                    email: Some(other_email.to_uppercase()),
                },
            )
            .await,
        Err(RepositoryError::Conflict)
    ));

    let (users, total) = repository
        .list(10_000, 0)
        .await
        .expect("user list should succeed");
    assert!(total >= 2);
    let index = users
        .iter()
        .position(|user| user.id == first.id)
        .expect("created user should appear in list");
    let (page, page_total) = repository
        .list(1, i64::try_from(index).expect("index should fit in i64"))
        .await
        .expect("user page should succeed");
    assert_eq!(page_total, total);
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, first.id);

    let session = UserSession {
        id: Uuid::new_v4(),
        user_id: first.id,
        token_hash: format!("contract-token-{suffix}"),
        expires_at: Utc::now() + Duration::hours(1),
        created_at: Utc::now(),
    };
    let created_session = repository
        .create_session(session.clone())
        .await
        .expect("session should be created");
    assert_eq!(created_session.id, session.id);

    assert_eq!(
        repository
            .find_active_session_user(session.token_hash.clone(), Utc::now())
            .await
            .expect("active session lookup should succeed"),
        Some(first.id)
    );
    assert_eq!(
        repository
            .find_active_session_user(
                session.token_hash.clone(),
                session.expires_at + Duration::seconds(1)
            )
            .await
            .expect("expired session lookup should succeed"),
        None
    );
    assert!(
        repository
            .revoke_session(session.token_hash.clone())
            .await
            .expect("session revoke should succeed")
    );
    assert!(
        !repository
            .revoke_session(session.token_hash.clone())
            .await
            .expect("second revoke should succeed")
    );
    assert_eq!(
        repository
            .find_active_session_user(session.token_hash, Utc::now())
            .await
            .expect("revoked session lookup should succeed"),
        None
    );

    assert!(
        repository
            .delete(first.id)
            .await
            .expect("delete should work")
    );
    assert!(
        !repository
            .delete(first.id)
            .await
            .expect("second delete should work")
    );
    assert!(
        repository
            .find_by_id(first.id)
            .await
            .expect("lookup should work")
            .is_none()
    );
    assert!(
        repository
            .find_credentials_by_email(email)
            .await
            .expect("credential lookup should work")
            .is_none()
    );
    assert!(
        repository
            .update(
                first.id,
                UserUpdate {
                    name: Some("Missing".to_owned()),
                    email: None,
                },
            )
            .await
            .expect("update should work")
            .is_none()
    );
    assert!(
        repository
            .delete(second.id)
            .await
            .expect("delete should work")
    );

    vec![first.id, second.id]
}

/// 验证回测仓储的保存、倒序分页、策略过滤、详情与未找到契约。
///
/// 返回创建过的全部记录 ID，供 PostgreSQL 测试做硬删除清理。
pub async fn assert_backtest_repository_contract(repository: &dyn BacktestRepository) -> Vec<Uuid> {
    let strategy_a = Uuid::new_v4();
    let strategy_b = Uuid::new_v4();
    let base = Utc::now();
    let make_run = |strategy_id: Uuid, created_at: chrono::DateTime<Utc>, suffix: &str| {
        let id = Uuid::new_v4();
        BacktestRun {
            id,
            strategy_id,
            strategy_name: format!("Contract Strategy {suffix}"),
            strategy_type: "MA_CROSS".to_owned(),
            symbol: "BTC-USDT".to_owned(),
            interval: "1h".to_owned(),
            start_time: base,
            end_time: base + Duration::hours(4),
            initial_capital: Decimal::new(10000, 0),
            fee_rate: Decimal::new(10, 4),
            slippage_rate: Decimal::new(5, 4),
            position_ratio: Decimal::ONE,
            result_json: format!(r#"{{"id":"{id}","suffix":"{suffix}"}}"#),
            created_at,
        }
    };

    let older = make_run(strategy_a, base, "older");
    let newer_one = make_run(strategy_a, base + Duration::seconds(2), "newer-one");
    let newer_two = make_run(strategy_a, base + Duration::seconds(2), "newer-two");
    let other_strategy = make_run(strategy_b, base + Duration::seconds(1), "other");

    for run in [&older, &newer_one, &newer_two, &other_strategy] {
        repository
            .save_run(run.clone())
            .await
            .expect("backtest run should be saved");
    }

    let mut expected_a = [newer_one.clone(), newer_two.clone(), older.clone()];
    expected_a.sort_by(|left, right| {
        right
            .created_at
            .cmp(&left.created_at)
            .then_with(|| right.id.cmp(&left.id))
    });

    let (filtered, total_a) = repository
        .list(10, 0, Some(strategy_a))
        .await
        .expect("filtered backtest list should succeed");
    assert_eq!(total_a, 3);
    assert_eq!(
        filtered.iter().map(|run| run.id).collect::<Vec<_>>(),
        expected_a.iter().map(|run| run.id).collect::<Vec<_>>()
    );

    let (page, page_total) = repository
        .list(1, 1, Some(strategy_a))
        .await
        .expect("backtest page should succeed");
    assert_eq!(page_total, 3);
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, expected_a[1].id);

    let (filtered_b, total_b) = repository
        .list(10, 0, Some(strategy_b))
        .await
        .expect("strategy filter should succeed");
    assert_eq!(total_b, 1);
    assert_eq!(filtered_b.len(), 1);
    assert_eq!(filtered_b[0].id, other_strategy.id);

    let loaded = repository
        .find_by_id(other_strategy.id)
        .await
        .expect("backtest lookup should succeed")
        .expect("saved backtest should exist");
    assert_eq!(loaded.strategy_id, strategy_b);
    assert_eq!(loaded.result_json, other_strategy.result_json);

    assert!(
        repository
            .find_by_id(Uuid::new_v4())
            .await
            .expect("missing lookup should succeed")
            .is_none()
    );

    vec![older.id, newer_one.id, newer_two.id, other_strategy.id]
}
