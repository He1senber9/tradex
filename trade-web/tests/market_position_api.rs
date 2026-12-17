//! 行情报价与持仓 API 的进程内路由集成测试。
//!
//! 测试通过内存仓储替换 PostgreSQL，覆盖 HTTP 契约、鉴权、校验和业务流程。

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use chrono::Utc;
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tower::ServiceExt;
use trade_web::{
    app,
    health::ReadinessCheck,
    models::{
        auth::UserSession,
        market::MarketQuote,
        order::{Order, OrderStatus},
        position::Position,
        user::User,
    },
    repository::{
        MarketQuoteRepository, OrderRepository, PositionRepository, RepositoryError, UserRepository,
    },
    services::{AuthService, MarketQuoteService, OrderService, PositionService, UserService},
    state::{AppSettings, AppState},
};
use uuid::Uuid;

const API_TOKEN: &str = "test-token-with-at-least-32-characters";

#[derive(Clone, Default)]
struct ReadyCheck;

impl ReadinessCheck for ReadyCheck {
    fn check(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Clone, Default)]
struct InMemoryUserRepository {
    users: Arc<Mutex<HashMap<Uuid, User>>>,
}

impl InMemoryUserRepository {
    fn seed(&self, user: User) {
        self.users
            .lock()
            .expect("user repository lock poisoned")
            .insert(user.id, user);
    }
}

impl UserRepository for InMemoryUserRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<User>, i64), RepositoryError>> {
        let users = self.users.clone();
        Box::pin(async move {
            let guard = users.lock().expect("user repository lock poisoned");
            let mut users: Vec<_> = guard.values().cloned().collect();
            users.sort_by_key(|left| left.created_at);
            let total = users.len() as i64;
            let page = users
                .into_iter()
                .skip(usize::try_from(offset).unwrap_or(usize::MAX))
                .take(usize::try_from(limit).unwrap_or(0))
                .collect();
            Ok((page, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<User>, RepositoryError>> {
        let users = self.users.clone();
        Box::pin(async move {
            Ok(users
                .lock()
                .expect("user repository lock poisoned")
                .get(&id)
                .cloned())
        })
    }

    fn find_credentials_by_email(
        &self,
        _email: String,
    ) -> BoxFuture<'_, Result<Option<(User, String)>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn create_session(
        &self,
        session: UserSession,
    ) -> BoxFuture<'_, Result<UserSession, RepositoryError>> {
        Box::pin(async move { Ok(session) })
    }

    fn find_active_session_user(
        &self,
        _token_hash: String,
        _now: chrono::DateTime<chrono::Utc>,
    ) -> BoxFuture<'_, Result<Option<Uuid>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn revoke_session(&self, _token_hash: String) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async { Ok(false) })
    }

    fn create(&self, user: User) -> BoxFuture<'_, Result<User, RepositoryError>> {
        let users = self.users.clone();
        Box::pin(async move {
            let mut guard = users.lock().expect("user repository lock poisoned");
            if guard.values().any(|existing| existing.email == user.email) {
                return Err(RepositoryError::Conflict);
            }
            guard.insert(user.id, user.clone());
            Ok(user)
        })
    }

    fn create_registered(
        &self,
        user: User,
        _password_hash: String,
    ) -> BoxFuture<'_, Result<User, RepositoryError>> {
        self.create(user)
    }

    fn update(
        &self,
        _id: Uuid,
        _name: Option<String>,
        _email: Option<String>,
    ) -> BoxFuture<'_, Result<Option<User>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        let users = self.users.clone();
        Box::pin(async move {
            Ok(users
                .lock()
                .expect("user repository lock poisoned")
                .remove(&id)
                .is_some())
        })
    }
}

#[derive(Clone, Default)]
struct InMemoryMarketRepository {
    quotes: Arc<Mutex<HashMap<Uuid, MarketQuote>>>,
}

impl MarketQuoteRepository for InMemoryMarketRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<MarketQuote>, i64), RepositoryError>> {
        let quotes = self.quotes.clone();
        Box::pin(async move {
            let guard = quotes.lock().expect("market repository lock poisoned");
            let mut items: Vec<_> = guard.values().cloned().collect();
            items.sort_by(|left, right| left.symbol.cmp(&right.symbol));
            let total = items.len() as i64;
            let page = items
                .into_iter()
                .skip(usize::try_from(offset).unwrap_or(usize::MAX))
                .take(usize::try_from(limit).unwrap_or(0))
                .collect();
            Ok((page, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<MarketQuote>, RepositoryError>> {
        let quotes = self.quotes.clone();
        Box::pin(async move {
            Ok(quotes
                .lock()
                .expect("market repository lock poisoned")
                .get(&id)
                .cloned())
        })
    }

    fn find_by_symbols(
        &self,
        symbols: &[String],
    ) -> BoxFuture<'_, Result<Vec<MarketQuote>, RepositoryError>> {
        let quotes = self.quotes.clone();
        let symbols = symbols.to_vec();
        Box::pin(async move {
            let guard = quotes.lock().expect("market repository lock poisoned");
            Ok(guard
                .values()
                .filter(|quote| symbols.contains(&quote.symbol))
                .cloned()
                .collect())
        })
    }

    fn create(&self, quote: MarketQuote) -> BoxFuture<'_, Result<MarketQuote, RepositoryError>> {
        let quotes = self.quotes.clone();
        Box::pin(async move {
            let mut guard = quotes.lock().expect("market repository lock poisoned");
            if guard
                .values()
                .any(|existing| existing.symbol == quote.symbol)
            {
                return Err(RepositoryError::Conflict);
            }
            guard.insert(quote.id, quote.clone());
            Ok(quote)
        })
    }

    fn update(
        &self,
        id: Uuid,
        name: Option<String>,
        price: Option<Decimal>,
        change_percent: Option<Decimal>,
    ) -> BoxFuture<'_, Result<Option<MarketQuote>, RepositoryError>> {
        let quotes = self.quotes.clone();
        Box::pin(async move {
            let mut guard = quotes.lock().expect("market repository lock poisoned");
            let Some(quote) = guard.get_mut(&id) else {
                return Ok(None);
            };
            if let Some(name) = name {
                quote.name = name;
            }
            if let Some(price) = price {
                quote.price = price;
            }
            if let Some(change_percent) = change_percent {
                quote.change_percent = change_percent;
            }
            quote.updated_at = Utc::now();
            Ok(Some(quote.clone()))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        let quotes = self.quotes.clone();
        Box::pin(async move {
            Ok(quotes
                .lock()
                .expect("market repository lock poisoned")
                .remove(&id)
                .is_some())
        })
    }
}

#[derive(Clone, Default)]
struct InMemoryPositionRepository {
    positions: Arc<Mutex<HashMap<Uuid, Position>>>,
}

impl PositionRepository for InMemoryPositionRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
        user_id: Option<Uuid>,
    ) -> BoxFuture<'_, Result<(Vec<Position>, i64), RepositoryError>> {
        let positions = self.positions.clone();
        Box::pin(async move {
            let guard = positions.lock().expect("position repository lock poisoned");
            let mut items: Vec<_> = guard
                .values()
                .filter(|position| user_id.is_none_or(|id| position.user_id == id))
                .cloned()
                .collect();
            items.sort_by(|left, right| {
                left.created_at
                    .cmp(&right.created_at)
                    .then_with(|| left.id.cmp(&right.id))
            });
            let total = items.len() as i64;
            let page = items
                .into_iter()
                .skip(usize::try_from(offset).unwrap_or(usize::MAX))
                .take(usize::try_from(limit).unwrap_or(0))
                .collect();
            Ok((page, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<Position>, RepositoryError>> {
        let positions = self.positions.clone();
        Box::pin(async move {
            Ok(positions
                .lock()
                .expect("position repository lock poisoned")
                .get(&id)
                .cloned())
        })
    }

    fn create(&self, position: Position) -> BoxFuture<'_, Result<Position, RepositoryError>> {
        let positions = self.positions.clone();
        Box::pin(async move {
            let mut guard = positions.lock().expect("position repository lock poisoned");
            if guard.values().any(|existing| {
                existing.user_id == position.user_id && existing.symbol == position.symbol
            }) {
                return Err(RepositoryError::Conflict);
            }
            guard.insert(position.id, position.clone());
            Ok(position)
        })
    }

    fn update(
        &self,
        id: Uuid,
        quantity: Option<i64>,
        avg_cost: Option<Decimal>,
    ) -> BoxFuture<'_, Result<Option<Position>, RepositoryError>> {
        let positions = self.positions.clone();
        Box::pin(async move {
            let mut guard = positions.lock().expect("position repository lock poisoned");
            let Some(position) = guard.get_mut(&id) else {
                return Ok(None);
            };
            if let Some(quantity) = quantity {
                position.quantity = quantity;
            }
            if let Some(avg_cost) = avg_cost {
                position.avg_cost = avg_cost;
            }
            position.updated_at = Utc::now();
            Ok(Some(position.clone()))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        let positions = self.positions.clone();
        Box::pin(async move {
            Ok(positions
                .lock()
                .expect("position repository lock poisoned")
                .remove(&id)
                .is_some())
        })
    }
}

#[derive(Clone, Default)]
struct InMemoryOrderRepository {
    orders: Arc<Mutex<HashMap<Uuid, Order>>>,
}

impl OrderRepository for InMemoryOrderRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
        user_id: Option<Uuid>,
        status: Option<String>,
    ) -> BoxFuture<'_, Result<(Vec<Order>, i64), RepositoryError>> {
        let orders = self.orders.clone();
        Box::pin(async move {
            let guard = orders.lock().expect("order repository lock poisoned");
            let mut items: Vec<_> = guard
                .values()
                .filter(|order| user_id.is_none_or(|id| order.user_id == id))
                .filter(|order| {
                    status
                        .as_deref()
                        .is_none_or(|value| order.status.as_str() == value)
                })
                .cloned()
                .collect();
            items.sort_by_key(|order| order.created_at);
            let total = items.len() as i64;
            let page = items
                .into_iter()
                .skip(usize::try_from(offset).unwrap_or(usize::MAX))
                .take(usize::try_from(limit).unwrap_or(0))
                .collect();
            Ok((page, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<Order>, RepositoryError>> {
        let orders = self.orders.clone();
        Box::pin(async move {
            Ok(orders
                .lock()
                .expect("order repository lock poisoned")
                .get(&id)
                .cloned())
        })
    }

    fn create(&self, order: Order) -> BoxFuture<'_, Result<Order, RepositoryError>> {
        let orders = self.orders.clone();
        Box::pin(async move {
            orders
                .lock()
                .expect("order repository lock poisoned")
                .insert(order.id, order.clone());
            Ok(order)
        })
    }

    fn update_status(
        &self,
        id: Uuid,
        status: OrderStatus,
    ) -> BoxFuture<'_, Result<Option<Order>, RepositoryError>> {
        let orders = self.orders.clone();
        Box::pin(async move {
            let mut guard = orders.lock().expect("order repository lock poisoned");
            let Some(order) = guard.get_mut(&id) else {
                return Ok(None);
            };
            order.status = status;
            order.updated_at = Utc::now();
            Ok(Some(order.clone()))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        let orders = self.orders.clone();
        Box::pin(async move {
            Ok(orders
                .lock()
                .expect("order repository lock poisoned")
                .remove(&id)
                .is_some())
        })
    }
}

/// 创建带有一个种子用户的测试应用。
fn test_app() -> (Router, Uuid) {
    let user_repository = Arc::new(InMemoryUserRepository::default());
    let now = Utc::now();
    let user_id = Uuid::new_v4();
    user_repository.seed(User {
        id: user_id,
        name: "Seed User".to_owned(),
        email: "seed@example.com".to_owned(),
        created_at: now,
        updated_at: now,
    });

    let user_service = UserService::new(user_repository.clone());
    let auth_service = AuthService::new(user_repository.clone());
    let market_repository: Arc<dyn MarketQuoteRepository> =
        Arc::new(InMemoryMarketRepository::default());
    let market_service = MarketQuoteService::new(market_repository.clone());
    let position_service = PositionService::new(
        Arc::new(InMemoryPositionRepository::default()),
        user_repository.clone(),
        market_repository,
    );
    let order_service = OrderService::new(
        Arc::new(InMemoryOrderRepository::default()),
        user_repository,
    );
    let state = AppState::new(
        user_service,
        auth_service,
        market_service,
        position_service,
        order_service,
        Arc::new(ReadyCheck),
        AppSettings::new(API_TOKEN),
    );
    (app(state), user_id)
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).expect("request should build"))
        .await
        .expect("request should succeed");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body should be readable");
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("response should be JSON")
    };
    (status, headers, value)
}

#[tokio::test]
async fn market_quote_crud_round_trip() {
    let (app, _) = test_app();
    let auth = Some(API_TOKEN);

    let (status, _, created) = call(
        &app,
        Method::POST,
        "/api/v1/market/quotes",
        auth,
        Some(json!({
            "symbol": " aapl ",
            "name": "Apple",
            "price": "189.12",
            "change_percent": "1.25"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["symbol"], "AAPL");
    assert_eq!(created["price"], "189.12");
    assert_eq!(created["change_percent"], "1.25");
    let id = created["id"].as_str().expect("id should be returned");

    let (status, _, list) = call(
        &app,
        Method::GET,
        "/api/v1/market/quotes?page=1&page_size=10",
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["total"], 1);
    assert_eq!(list["items"][0]["symbol"], "AAPL");

    let (status, _, fetched) = call(
        &app,
        Method::GET,
        &format!("/api/v1/market/quotes/{id}"),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["name"], "Apple");

    let (status, _, updated) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/market/quotes/{id}"),
        auth,
        Some(json!({"name": "Apple Inc.", "price": "190.5"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "Apple Inc.");
    assert_eq!(updated["price"], "190.5");

    let (status, _, empty_update) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/market/quotes/{id}"),
        auth,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(empty_update["code"], "VALIDATION_ERROR");

    let (status, _, duplicate) = call(
        &app,
        Method::POST,
        "/api/v1/market/quotes",
        auth,
        Some(json!({
            "symbol": "aapl",
            "name": "Apple Dup",
            "price": "1",
            "change_percent": "0"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(duplicate["code"], "MARKET_QUOTE_CONFLICT");

    let (status, _, invalid) = call(
        &app,
        Method::POST,
        "/api/v1/market/quotes",
        auth,
        Some(json!({
            "symbol": "bad symbol",
            "name": "Bad",
            "price": "1",
            "change_percent": "0"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(invalid["field"], "symbol");

    let (status, _, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/market/quotes/{id}"),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, missing) = call(
        &app,
        Method::GET,
        &format!("/api/v1/market/quotes/{id}"),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["code"], "MARKET_QUOTE_NOT_FOUND");
}

#[tokio::test]
async fn market_and_position_routes_require_auth() {
    let (app, _) = test_app();
    let (status, _, _) = call(&app, Method::GET, "/api/v1/market/quotes", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = call(&app, Method::GET, "/api/v1/positions", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn position_crud_round_trip() {
    let (app, user_id) = test_app();
    let auth = Some(API_TOKEN);

    let (status, _, _) = call(
        &app,
        Method::POST,
        "/api/v1/market/quotes",
        auth,
        Some(json!({
            "symbol": "AAPL",
            "name": "Apple",
            "price": "189.12",
            "change_percent": "1.25"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, created) = call(
        &app,
        Method::POST,
        "/api/v1/positions",
        auth,
        Some(json!({
            "user_id": user_id.to_string(),
            "symbol": "aapl",
            "quantity": 10,
            "avg_cost": "180.25"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["symbol"], "AAPL");
    assert_eq!(created["quantity"], 10);
    assert_eq!(created["avg_cost"], "180.25");
    assert_eq!(created["market_price"], "189.12");
    assert_eq!(created["market_value"], "1891.20");
    assert_eq!(created["unrealized_pnl"], "88.70");
    let id = created["id"].as_str().expect("id should be returned");

    let (status, _, duplicate) = call(
        &app,
        Method::POST,
        "/api/v1/positions",
        auth,
        Some(json!({
            "user_id": user_id.to_string(),
            "symbol": "AAPL",
            "quantity": 5,
            "avg_cost": "180"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(duplicate["code"], "POSITION_CONFLICT");

    let (status, _, missing_user) = call(
        &app,
        Method::POST,
        "/api/v1/positions",
        auth,
        Some(json!({
            "user_id": Uuid::new_v4().to_string(),
            "symbol": "MSFT",
            "quantity": 5,
            "avg_cost": "400"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing_user["code"], "USER_NOT_FOUND");

    let (status, _, invalid_quantity) = call(
        &app,
        Method::POST,
        "/api/v1/positions",
        auth,
        Some(json!({
            "user_id": user_id.to_string(),
            "symbol": "MSFT",
            "quantity": 0,
            "avg_cost": "400"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(invalid_quantity["field"], "quantity");

    let (status, _, list) = call(
        &app,
        Method::GET,
        &format!("/api/v1/positions?page=1&page_size=10&user_id={user_id}"),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["total"], 1);
    assert_eq!(list["items"][0]["symbol"], "AAPL");

    let (status, _, other_user_list) = call(
        &app,
        Method::GET,
        &format!("/api/v1/positions?user_id={}", Uuid::new_v4()),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other_user_list["total"], 0);

    let (status, _, updated) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/positions/{id}"),
        auth,
        Some(json!({"quantity": 15, "avg_cost": "181.3"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["quantity"], 15);
    assert_eq!(updated["avg_cost"], "181.3");
    assert_eq!(updated["market_value"], "2836.80");
    assert_eq!(updated["unrealized_pnl"], "117.30");

    let (status, _, _) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/positions/{id}"),
        auth,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, _, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/positions/{id}"),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, missing) = call(
        &app,
        Method::GET,
        &format!("/api/v1/positions/{id}"),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["code"], "POSITION_NOT_FOUND");
}

#[tokio::test]
async fn localizes_invalid_position_id_and_documents_new_paths() {
    let (app, _) = test_app();
    let request = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/positions/not-a-uuid")
        .header(header::AUTHORIZATION, format!("Bearer {API_TOKEN}"))
        .header(header::ACCEPT_LANGUAGE, "en-US");
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).expect("request should build"))
        .await
        .expect("request should succeed");
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body should be readable");
    let body: Value = serde_json::from_slice(&bytes).expect("response should be JSON");
    assert_eq!(body["message"], "position id must be a valid UUID");

    let (status, _, openapi) = call(&app, Method::GET, "/openapi.json", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(openapi["paths"]["/market/quotes"].is_object());
    assert!(openapi["paths"]["/positions"].is_object());
}

#[tokio::test]
async fn order_lifecycle_and_status_transitions() {
    let (app, user_id) = test_app();
    let auth = Some(API_TOKEN);

    let (status, _, created) = call(
        &app,
        Method::POST,
        "/api/v1/orders",
        auth,
        Some(json!({
            "user_id": user_id.to_string(),
            "symbol": " aapl ",
            "side": "buy",
            "quantity": 10,
            "price": "189.12"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["symbol"], "AAPL");
    assert_eq!(created["side"], "buy");
    assert_eq!(created["status"], "pending");
    assert_eq!(created["price"], "189.12");
    let id = created["id"].as_str().expect("id should be returned");

    let (status, _, list) = call(
        &app,
        Method::GET,
        &format!("/api/v1/orders?status=pending&user_id={user_id}"),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["total"], 1);

    let (status, _, filled) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/orders/{id}"),
        auth,
        Some(json!({"status": "filled"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(filled["status"], "filled");

    let (status, _, rejected) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/orders/{id}"),
        auth,
        Some(json!({"status": "cancelled"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(rejected["field"], "status");

    let (status, _, missing_user) = call(
        &app,
        Method::POST,
        "/api/v1/orders",
        auth,
        Some(json!({
            "user_id": Uuid::new_v4().to_string(),
            "symbol": "AAPL",
            "side": "sell",
            "quantity": 1,
            "price": "1"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing_user["code"], "USER_NOT_FOUND");

    let (status, _, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/orders/{id}"),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, missing) = call(
        &app,
        Method::GET,
        &format!("/api/v1/orders/{id}"),
        auth,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["code"], "ORDER_NOT_FOUND");
}
