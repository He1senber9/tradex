//! 用户 API 的进程内路由集成测试。
//!
//! 测试通过内存仓储替换 PostgreSQL，只验证 HTTP 契约、鉴权、校验和业务流程。
//! 真实 SQL 和迁移由 `postgres_user_service.rs` 单独覆盖。

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tower::ServiceExt;
use trade_web::{
    app,
    error::AppError,
    health::ReadinessCheck,
    i18n::Locale,
    models::{
        auth::UserSession,
        market::{ExchangeTicker, MarketQuote},
        order::{Order, OrderStatus},
        position::Position,
        strategy::Strategy,
        strategy_template::StrategyTemplate,
        user::User,
    },
    repository::{
        MarketQuoteRepository, OrderRepository, PositionRepository, RepositoryError,
        StrategyRepository, StrategyTemplateRepository, UserRepository,
    },
    services::{
        AuthService, BacktestService, ExchangeMarketSource, ExchangeService, MarketQuoteService,
        OrderService, PositionService, StrategyService, StrategyTemplateService, UserService,
    },
    state::{AppServices, AppSettings, AppState},
};
use uuid::Uuid;

// 该值只用于测试；长度满足 `AppState::new` 的最小 Token 限制。
const API_TOKEN: &str = "test-token-with-at-least-32-characters";
const ROTATED_API_TOKEN: &str = "rotated-token-with-at-least-32-characters";

#[derive(Clone, Default)]
/// 始终报告依赖可用的测试就绪检查器。
struct ReadyCheck;

impl ReadinessCheck for ReadyCheck {
    fn check(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Clone, Default)]
/// 始终报告依赖不可用的测试就绪检查器。
struct NotReadyCheck;

impl ReadinessCheck for NotReadyCheck {
    fn check(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("database unavailable".to_owned()) })
    }
}

type InMemorySession = (Uuid, DateTime<Utc>, bool);

#[derive(Clone, Default)]
/// 线程安全的内存用户仓储，用于隔离测试环境。
struct InMemoryUserRepository {
    /// 使用互斥锁模拟仓储的共享可变状态。
    users: Arc<Mutex<HashMap<Uuid, User>>>,
    /// 保存注册用户密码哈希，验证仓储契约不会丢失凭据。
    password_hashes: Arc<Mutex<HashMap<Uuid, String>>>,
    /// 令牌哈希到 `(用户 ID, 过期时间, 是否撤销)` 的内存会话表。
    sessions: Arc<Mutex<HashMap<String, InMemorySession>>>,
}

impl UserRepository for InMemoryUserRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<User>, i64), RepositoryError>> {
        let users = self.users.clone();
        Box::pin(async move {
            // 与 PostgreSQL 实现保持一致：按创建时间和 ID 稳定排序后分页。
            let guard = users.lock().expect("user repository lock poisoned");
            let mut users: Vec<_> = guard.values().cloned().collect();
            users.sort_by(|left, right| {
                left.created_at
                    .cmp(&right.created_at)
                    .then_with(|| left.id.cmp(&right.id))
            });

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
            // 内存实现直接删除记录，因此不再区分软删除状态。
            Ok(users
                .lock()
                .expect("user repository lock poisoned")
                .get(&id)
                .cloned())
        })
    }

    fn find_credentials_by_email(
        &self,
        email: String,
    ) -> BoxFuture<'_, Result<Option<(User, String)>, RepositoryError>> {
        let users = self.users.clone();
        let password_hashes = self.password_hashes.clone();
        Box::pin(async move {
            let user = users
                .lock()
                .expect("user repository lock poisoned")
                .values()
                .find(|user| user.email == email)
                .cloned();
            let Some(user) = user else {
                return Ok(None);
            };
            let hash = password_hashes
                .lock()
                .expect("password hash lock poisoned")
                .get(&user.id)
                .cloned();
            Ok(hash.map(|hash| (user, hash)))
        })
    }

    fn create_session(
        &self,
        session: UserSession,
    ) -> BoxFuture<'_, Result<UserSession, RepositoryError>> {
        let sessions = self.sessions.clone();
        Box::pin(async move {
            sessions.lock().expect("session lock poisoned").insert(
                session.token_hash.clone(),
                (session.user_id, session.expires_at, false),
            );
            Ok(session)
        })
    }

    fn find_active_session_user(
        &self,
        token_hash: String,
        now: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Option<Uuid>, RepositoryError>> {
        let sessions = self.sessions.clone();
        let users = self.users.clone();
        Box::pin(async move {
            let entry = sessions
                .lock()
                .expect("session lock poisoned")
                .get(&token_hash)
                .copied();
            let Some((user_id, expires_at, revoked)) = entry else {
                return Ok(None);
            };
            if revoked || expires_at <= now {
                return Ok(None);
            }
            let exists = users
                .lock()
                .expect("user repository lock poisoned")
                .contains_key(&user_id);
            Ok(exists.then_some(user_id))
        })
    }

    fn revoke_session(&self, token_hash: String) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        let sessions = self.sessions.clone();
        Box::pin(async move {
            let mut guard = sessions.lock().expect("session lock poisoned");
            match guard.get_mut(&token_hash) {
                Some((_, _, revoked)) if !*revoked => {
                    *revoked = true;
                    Ok(true)
                }
                _ => Ok(false),
            }
        })
    }

    fn create(&self, user: User) -> BoxFuture<'_, Result<User, RepositoryError>> {
        let users = self.users.clone();
        Box::pin(async move {
            let mut guard = users.lock().expect("user repository lock poisoned");
            // 模拟数据库唯一索引，保证大小写规范化后的邮箱不可重复。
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
        password_hash: String,
    ) -> BoxFuture<'_, Result<User, RepositoryError>> {
        let users = self.users.clone();
        let password_hashes = self.password_hashes.clone();
        Box::pin(async move {
            let mut guard = users.lock().expect("user repository lock poisoned");
            if guard.values().any(|existing| existing.email == user.email) {
                return Err(RepositoryError::Conflict);
            }
            guard.insert(user.id, user.clone());
            password_hashes
                .lock()
                .expect("password hash lock poisoned")
                .insert(user.id, password_hash);
            Ok(user)
        })
    }

    fn update(
        &self,
        id: Uuid,
        name: Option<String>,
        email: Option<String>,
    ) -> BoxFuture<'_, Result<Option<User>, RepositoryError>> {
        let users = self.users.clone();
        Box::pin(async move {
            let mut guard = users.lock().expect("user repository lock poisoned");
            // 更新邮箱时排除当前用户，否则未修改邮箱也会被误判为冲突。
            if guard.values().any(|existing| {
                existing.id != id && email.as_ref().is_some_and(|email| &existing.email == email)
            }) {
                return Err(RepositoryError::Conflict);
            }

            let Some(user) = guard.get_mut(&id) else {
                return Ok(None);
            };
            if let Some(name) = name {
                user.name = name;
            }
            if let Some(email) = email {
                user.email = email;
            }
            user.updated_at = Utc::now();
            Ok(Some(user.clone()))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        let users = self.users.clone();
        let password_hashes = self.password_hashes.clone();
        Box::pin(async move {
            // `remove` 的返回值同时表达删除是否实际发生。
            let removed = users
                .lock()
                .expect("user repository lock poisoned")
                .remove(&id)
                .is_some();
            password_hashes
                .lock()
                .expect("password hash lock poisoned")
                .remove(&id);
            Ok(removed)
        })
    }
}

#[derive(Clone, Default)]
/// 用户 API 测试不访问行情仓储，提供最小空实现。
struct EmptyMarketRepository;

impl MarketQuoteRepository for EmptyMarketRepository {
    fn list(
        &self,
        _limit: i64,
        _offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<MarketQuote>, i64), RepositoryError>> {
        Box::pin(async { Ok((Vec::new(), 0)) })
    }

    fn find_by_id(&self, _id: Uuid) -> BoxFuture<'_, Result<Option<MarketQuote>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn find_by_symbols(
        &self,
        _symbols: &[String],
    ) -> BoxFuture<'_, Result<Vec<MarketQuote>, RepositoryError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn create(&self, _quote: MarketQuote) -> BoxFuture<'_, Result<MarketQuote, RepositoryError>> {
        Box::pin(async { Err(RepositoryError::Conflict) })
    }

    fn update(
        &self,
        _id: Uuid,
        _name: Option<String>,
        _price: Option<rust_decimal::Decimal>,
        _change_percent: Option<rust_decimal::Decimal>,
    ) -> BoxFuture<'_, Result<Option<MarketQuote>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn delete(&self, _id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async { Ok(false) })
    }
}

#[derive(Clone, Default)]
/// 用户 API 测试不访问持仓仓储，提供最小空实现。
struct EmptyPositionRepository;

impl PositionRepository for EmptyPositionRepository {
    fn list(
        &self,
        _limit: i64,
        _offset: i64,
        _user_id: Option<Uuid>,
    ) -> BoxFuture<'_, Result<(Vec<Position>, i64), RepositoryError>> {
        Box::pin(async { Ok((Vec::new(), 0)) })
    }

    fn find_by_id(&self, _id: Uuid) -> BoxFuture<'_, Result<Option<Position>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn create(&self, _position: Position) -> BoxFuture<'_, Result<Position, RepositoryError>> {
        Box::pin(async { Err(RepositoryError::Conflict) })
    }

    fn update(
        &self,
        _id: Uuid,
        _quantity: Option<i64>,
        _avg_cost: Option<rust_decimal::Decimal>,
    ) -> BoxFuture<'_, Result<Option<Position>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn delete(&self, _id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async { Ok(false) })
    }
}

#[derive(Clone, Default)]
/// 用户 API 测试不访问委托单仓储，提供最小空实现。
struct EmptyOrderRepository;

impl OrderRepository for EmptyOrderRepository {
    fn list(
        &self,
        _limit: i64,
        _offset: i64,
        _user_id: Option<Uuid>,
        _status: Option<String>,
    ) -> BoxFuture<'_, Result<(Vec<Order>, i64), RepositoryError>> {
        Box::pin(async { Ok((Vec::new(), 0)) })
    }

    fn find_by_id(&self, _id: Uuid) -> BoxFuture<'_, Result<Option<Order>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn create(&self, _order: Order) -> BoxFuture<'_, Result<Order, RepositoryError>> {
        Box::pin(async { Err(RepositoryError::Conflict) })
    }

    fn update_status(
        &self,
        _id: Uuid,
        _status: OrderStatus,
    ) -> BoxFuture<'_, Result<Option<Order>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn delete(&self, _id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async { Ok(false) })
    }
}

/// 组装测试所需的最小行情、持仓与委托服务。
fn stub_services(
    users: Arc<dyn UserRepository>,
) -> (MarketQuoteService, PositionService, OrderService) {
    let markets: Arc<dyn MarketQuoteRepository> = Arc::new(EmptyMarketRepository);
    (
        MarketQuoteService::new(markets.clone()),
        PositionService::new(Arc::new(EmptyPositionRepository), users.clone(), markets),
        OrderService::new(Arc::new(EmptyOrderRepository), users),
    )
}

/// 返回固定行情快照的数据源，避免测试访问外部网络。
struct StubExchangeSource;

impl ExchangeMarketSource for StubExchangeSource {
    fn ticker(
        &self,
        _exchange: trade_core::models::market::ExchangeMarket,
        symbol: String,
    ) -> BoxFuture<'_, Result<ExchangeTicker, AppError>> {
        Box::pin(async move {
            Ok(ExchangeTicker {
                exchange: "binance".to_owned(),
                symbol,
                price: rust_decimal::Decimal::new(4431099, 2),
                change_percent: rust_decimal::Decimal::new(-2752, 3),
                updated_at: Utc::now(),
            })
        })
    }

    fn klines(
        &self,
        _exchange: trade_core::models::market::ExchangeMarket,
        _symbol: String,
        _interval: trade_core::models::market::KlineInterval,
        _limit: u32,
    ) -> BoxFuture<'_, Result<Vec<trade_core::models::market::ExchangeKline>, AppError>> {
        Box::pin(async move { Ok(Vec::new()) })
    }

    fn depth(
        &self,
        _exchange: trade_core::models::market::ExchangeMarket,
        symbol: String,
        _limit: u32,
    ) -> BoxFuture<'_, Result<trade_core::models::market::ExchangeOrderBook, AppError>> {
        Box::pin(async move {
            Ok(trade_core::models::market::ExchangeOrderBook {
                exchange: "binance".to_owned(),
                symbol,
                last_update_id: 1,
                bids: Vec::new(),
                asks: Vec::new(),
                updated_at: Utc::now(),
            })
        })
    }
}

/// 始终返回空的策略仓储，用于非策略测试。
struct EmptyStrategyRepository;

impl StrategyRepository for EmptyStrategyRepository {
    fn list(
        &self,
        _limit: i64,
        _offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<Strategy>, i64), RepositoryError>> {
        Box::pin(async { Ok((Vec::new(), 0)) })
    }

    fn find_by_id(&self, _id: Uuid) -> BoxFuture<'_, Result<Option<Strategy>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn create(&self, _strategy: Strategy) -> BoxFuture<'_, Result<Strategy, RepositoryError>> {
        Box::pin(async { Err(RepositoryError::Conflict) })
    }

    fn update(
        &self,
        _id: Uuid,
        _name: Option<String>,
        _strategy_type: Option<String>,
        _symbol: Option<String>,
        _parameters: Option<Value>,
    ) -> BoxFuture<'_, Result<Option<Strategy>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn delete(&self, _id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async { Ok(false) })
    }
}

fn stub_strategy_service() -> StrategyService {
    StrategyService::new(Arc::new(EmptyStrategyRepository))
}

struct EmptyStrategyTemplateRepository;

impl StrategyTemplateRepository for EmptyStrategyTemplateRepository {
    fn list(
        &self,
        _limit: i64,
        _offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<StrategyTemplate>, i64), RepositoryError>> {
        Box::pin(async { Ok((Vec::new(), 0)) })
    }

    fn find_by_id(
        &self,
        _id: Uuid,
    ) -> BoxFuture<'_, Result<Option<StrategyTemplate>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn create(
        &self,
        _template: StrategyTemplate,
    ) -> BoxFuture<'_, Result<StrategyTemplate, RepositoryError>> {
        Box::pin(async { Err(RepositoryError::Conflict) })
    }

    fn update(
        &self,
        _id: Uuid,
        _name: Option<String>,
        _strategy_type: Option<String>,
        _default_parameters: Option<String>,
    ) -> BoxFuture<'_, Result<Option<StrategyTemplate>, RepositoryError>> {
        Box::pin(async { Ok(None) })
    }

    fn delete(&self, _id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        Box::pin(async { Ok(false) })
    }
}

fn stub_strategy_template_service() -> StrategyTemplateService {
    StrategyTemplateService::new(Arc::new(EmptyStrategyTemplateRepository))
}

/// 创建使用固定交易所数据源的服务。
fn stub_exchange_service() -> ExchangeService {
    ExchangeService::new(Arc::new(StubExchangeSource))
}

/// 为每个测试创建独立的内存仓储和完整应用路由。
fn test_app() -> Router {
    test_app_with_settings(AppSettings::new(API_TOKEN))
}

/// 使用指定 HTTP 设置构建测试应用。
fn test_app_with_settings(settings: AppSettings) -> Router {
    let repository: Arc<dyn UserRepository> = Arc::new(InMemoryUserRepository::default());
    let service = UserService::new(repository.clone());
    let auth_service = AuthService::new(repository.clone());
    let (market_service, position_service, order_service) = stub_services(repository);
    let exchange = stub_exchange_service();
    let strategy = stub_strategy_service();
    let backtest = BacktestService::stub(exchange.clone(), strategy.clone());
    app(AppState::new(
        AppServices {
            user: service,
            auth: auth_service,
            market: market_service,
            exchange,
            position: position_service,
            order: order_service,
            strategy,
            strategy_template: stub_strategy_template_service(),
            backtest,
        },
        Arc::new(ReadyCheck),
        settings,
    ))
}

/// 发送测试请求并把响应统一解析为 JSON。
///
/// `204 No Content` 等无响应体场景会解析为 [`Value::Null`]。
async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let (status, _, value) = call_with_headers(app, method, uri, token, body, None).await;
    (status, value)
}

/// 发送带可选 `Accept-Language` 的请求，并返回状态码、响应头和 JSON 响应体。
async fn call_with_headers(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    accept_language: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::ACCEPT, "application/json");
    if let Some(accept_language) = accept_language {
        builder = builder.header(header::ACCEPT_LANGUAGE, accept_language);
    }
    if let Some(token) = token {
        // 只在调用方明确传入 Token 时添加认证头，便于测试 401 场景。
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }

    let request = builder
        .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
        .expect("valid test request");
    let response = app
        .clone()
        // 克隆 Router 后执行一次请求，不启动真实 TCP 监听端口。
        .oneshot(request)
        .await
        .expect("router should respond");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("response body should be readable");
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("response should contain JSON")
    };

    (status, headers, value)
}

/// 使用有效 Token 创建用户，供多个测试复用。
async fn create_user(app: &Router, name: &str, email: &str) -> (StatusCode, Value) {
    call(
        app,
        Method::POST,
        "/api/v1/users",
        Some(API_TOKEN),
        Some(json!({ "name": name, "email": email })),
    )
    .await
}

/// 通过公开注册接口创建带密码的用户。
async fn register_user(
    app: &Router,
    name: &str,
    email: &str,
    password: &str,
) -> (StatusCode, Value) {
    call(
        app,
        Method::POST,
        "/api/v1/auth/register",
        None,
        Some(json!({ "name": name, "email": email, "password": password })),
    )
    .await
}

#[tokio::test]
/// 验证创建、读取、更新、删除和删除后查询的完整状态流转。
async fn supports_user_crud_round_trip() {
    let app = test_app();
    let (status, created) = create_user(&app, "  Alice  ", "Alice@Example.COM").await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["name"], "Alice");
    assert_eq!(created["email"], "alice@example.com");
    assert!(created.get("password_hash").is_none());

    // 解析服务端生成的 UUID，并验证单项资源接口。
    let id = created["id"].as_str().expect("created user ID");
    let (status, fetched) = call(
        &app,
        Method::GET,
        &format!("/api/v1/users/{id}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["name"], "Alice");

    let (status, updated) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/users/{id}"),
        Some(API_TOKEN),
        Some(json!({ "name": "Alice Chen" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "Alice Chen");

    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/users/{id}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // 软删除后资源必须表现为不存在。
    let (status, body) = call(
        &app,
        Method::GET,
        &format!("/api/v1/users/{id}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "USER_NOT_FOUND");
}

#[tokio::test]
/// 验证公开注册、输入规范化、密码校验和响应脱敏。
async fn registers_users_without_exposing_password() {
    let app = test_app();

    let (status, created) = register_user(
        &app,
        "  Alice  ",
        "Alice@Example.COM",
        "correct horse battery staple",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["name"], "Alice");
    assert_eq!(created["email"], "alice@example.com");
    assert!(created.get("password").is_none());
    assert!(created.get("password_hash").is_none());

    // 注册用户随后可通过受保护的查询接口读取。
    let id = created["id"].as_str().expect("registered user ID");
    let (status, fetched) = call(
        &app,
        Method::GET,
        &format!("/api/v1/users/{id}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["email"], "alice@example.com");

    // 邮箱按规范化后的值保持唯一。
    let (status, conflict) =
        register_user(&app, "Other", "ALICE@example.com", "another valid password").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["code"], "USER_CONFLICT");

    let (status, headers, body) = call_with_headers(
        &app,
        Method::POST,
        "/api/v1/auth/register",
        None,
        Some(json!({
            "name": "Bob",
            "email": "bob@example.com",
            "password": "short"
        })),
        Some("en-US"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["field"], "password");
    assert_eq!(
        body["message"],
        "password must contain at least 8 characters"
    );
    assert_eq!(headers.get(header::CONTENT_LANGUAGE).unwrap(), "en-US");
}

#[tokio::test]
/// 验证输入规范化、重复邮箱冲突和未知字段拒绝。
async fn validates_input_and_rejects_duplicate_email() {
    let app = test_app();
    let (status, _) = create_user(&app, "Alice", "alice@example.com").await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, body) = create_user(&app, "Other", "ALICE@example.com").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "USER_CONFLICT");

    let (status, body) = create_user(&app, "  ", "invalid-email").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_ERROR");

    // `deny_unknown_fields` 必须阻止客户端注入未开放字段。
    let (status, body) = call(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(API_TOKEN),
        Some(json!({
            "name": "Alice",
            "email": "alice2@example.com",
            "role": "admin"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_ERROR");
}

#[tokio::test]
/// 验证 `Accept-Language` 协商、中英文错误文案以及响应语言头。
async fn localizes_errors_by_accept_language() {
    let app = test_app();
    let invalid = json!({ "name": "  ", "email": "invalid-email" });

    let (status, headers, body) = call_with_headers(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(API_TOKEN),
        Some(invalid.clone()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_ERROR");
    assert_eq!(body["message"], "name 不能为空");
    assert_eq!(headers.get(header::CONTENT_LANGUAGE).unwrap(), "zh-CN");
    assert!(headers.get_all(header::VARY).iter().any(|value| {
        value
            .to_str()
            .is_ok_and(|value| value.eq_ignore_ascii_case("accept-language"))
    }));

    // 请求头先列出不支持的语言时，应继续按 q 权重匹配英语。
    let (status, headers, body) = call_with_headers(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(API_TOKEN),
        Some(invalid),
        Some("fr-FR, en;q=0.9, zh-CN;q=0.5"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_ERROR");
    assert_eq!(body["message"], "name must not be empty");
    assert_eq!(headers.get(header::CONTENT_LANGUAGE).unwrap(), "en-US");

    let (status, _, body) = call_with_headers(
        &app,
        Method::GET,
        "/api/v1/users",
        None,
        None,
        Some("en-US"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["message"], "missing or invalid access token");

    let (status, _) = create_user(&app, "Alice", "alice@example.com").await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _, body) = call_with_headers(
        &app,
        Method::POST,
        "/api/v1/users",
        Some(API_TOKEN),
        Some(json!({ "name": "Other", "email": "alice@example.com" })),
        Some("en-US"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["message"], "email is already in use");

    // 默认语言可通过 AppSettings 配置，未传 Accept-Language 时生效。
    let english_app =
        test_app_with_settings(AppSettings::new(API_TOKEN).with_default_locale(Locale::EnUs));
    let (status, headers, body) = call_with_headers(
        &english_app,
        Method::POST,
        "/api/v1/users",
        Some(API_TOKEN),
        Some(json!({ "name": "  ", "email": "invalid-email" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["message"], "name must not be empty");
    assert_eq!(headers.get(header::CONTENT_LANGUAGE).unwrap(), "en-US");
}

#[tokio::test]
/// 验证分页结果结构和最大页大小限制。
async fn paginates_and_limits_page_size() {
    let app = test_app();
    create_user(&app, "Alice", "alice@example.com").await;
    create_user(&app, "Bob", "bob@example.com").await;
    create_user(&app, "Carol", "carol@example.com").await;

    let (status, page) = call(
        &app,
        Method::GET,
        "/api/v1/users?page=2&page_size=1",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["page"], 2);
    assert_eq!(page["page_size"], 1);
    assert_eq!(page["total"], 3);
    assert_eq!(page["items"].as_array().unwrap().len(), 1);

    // 超过上限的 page_size 必须由 service 拒绝并指出字段名。
    let (status, body) = call(
        &app,
        Method::GET,
        "/api/v1/users?page_size=101",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["field"], "page_size");
}

#[tokio::test]
/// 验证缺失 Token 和错误 Token 都返回统一的 401 响应。
async fn requires_a_valid_bearer_token() {
    let app = test_app();
    let (status, body) = call(&app, Method::GET, "/api/v1/users", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "UNAUTHORIZED");

    let (status, body) = call(
        &app,
        Method::GET,
        "/api/v1/users",
        Some("wrong-token-with-at-least-32-characters"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "UNAUTHORIZED");
}

#[tokio::test]
/// 验证文档和健康检查不要求 API Token。
async fn exposes_public_docs_and_health() {
    let app = test_app();
    let (status, spec) = call(&app, Method::GET, "/openapi.json", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(spec["openapi"], "3.1.0");
    assert!(spec["paths"]["/auth/register"]["post"].is_object());
    assert!(
        spec["paths"]["/auth/register"]["post"]
            .get("security")
            .is_none()
    );
    assert!(spec["paths"]["/users"]["get"].is_object());
    assert!(spec["paths"]["/users"]["get"]["security"].is_array());
    assert!(spec["paths"]["/users"]["post"].is_object());
    assert!(spec["paths"]["/users/{id}"]["patch"].is_object());
    assert_eq!(
        spec["components"]["securitySchemes"]["bearer_auth"]["scheme"],
        "bearer"
    );

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let (status, readiness) = call(&app, Method::GET, "/health/ready", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(readiness["status"], "ready");
}

#[tokio::test]
/// 验证请求 ID 回写和多个 Token 的灰度轮换。
async fn propagates_request_id_and_accepts_rotated_token() {
    let app = test_app_with_settings(
        AppSettings::new(API_TOKEN)
            .with_api_tokens(vec![API_TOKEN.to_owned(), ROTATED_API_TOKEN.to_owned()]),
    );
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(response.headers().contains_key("x-request-id"));

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health")
                .header("x-request-id", "caller-request-id")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        response.headers().get("x-request-id").unwrap(),
        "caller-request-id"
    );

    let (status, _) = call(
        &app,
        Method::GET,
        "/api/v1/users",
        Some(ROTATED_API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
/// 验证数据库不可用时 readiness 返回 503，而存活探针仍保持健康。
async fn reports_database_readiness_failure() {
    let repository: Arc<dyn UserRepository> = Arc::new(InMemoryUserRepository::default());
    let service = UserService::new(repository.clone());
    let auth_service = AuthService::new(repository.clone());
    let (market_service, position_service, order_service) = stub_services(repository);
    let exchange = stub_exchange_service();
    let strategy = stub_strategy_service();
    let backtest = BacktestService::stub(exchange.clone(), strategy.clone());
    let app = app(AppState::new(
        AppServices {
            user: service,
            auth: auth_service,
            market: market_service,
            exchange,
            position: position_service,
            order: order_service,
            strategy,
            strategy_template: stub_strategy_template_service(),
            backtest,
        },
        Arc::new(NotReadyCheck),
        AppSettings::new(API_TOKEN),
    ));

    let (status, readiness) = call(&app, Method::GET, "/health/ready", None, None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(readiness["status"], "not_ready");

    let (status, liveness) = call(&app, Method::GET, "/health/live", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(liveness["status"], "ok");
}

#[tokio::test]
async fn logs_in_with_password_and_revokes_session_token() {
    let app = test_app();
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/v1/auth/register",
        None,
        Some(json!({
            "name": "Alice",
            "email": "alice@example.com",
            "password": "correct horse battery staple"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, login) = call(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({
            "email": " Alice@Example.com ",
            "password": "correct horse battery staple"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(login["user"]["email"], "alice@example.com");
    let token = login["token"].as_str().expect("token should be returned");
    assert_eq!(token.len(), 64);

    let (status, me) = call(&app, Method::GET, "/api/v1/auth/me", Some(token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["email"], "alice@example.com");

    let (status, forbidden) = call(&app, Method::GET, "/api/v1/users", Some(token), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(forbidden["code"], "FORBIDDEN");

    let (status, invalid) = call(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({
            "email": "alice@example.com",
            "password": "wrong-password"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(invalid["code"], "INVALID_CREDENTIALS");

    let (status, _) = call(&app, Method::POST, "/api/v1/auth/logout", Some(token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _) = call(&app, Method::GET, "/api/v1/users", Some(token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
