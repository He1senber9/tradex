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
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tower::ServiceExt;
use trade_web::{
    app,
    error::AppError,
    health::ReadinessCheck,
    models::{
        auth::UserSession,
        binance::{BinancePosition, BinancePositionSide},
        market::{
            ExchangeKline, ExchangeLatency, ExchangeLatencyList, ExchangeOrderBook,
            ExchangeOrderBookLevel, ExchangeTicker, KlineInterval, MarketQuote,
        },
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
        AuthService, BacktestService, ExchangeAccountSource, ExchangeLatencyProbe,
        ExchangeMarketSource, ExchangeService, MarketQuoteService, OrderService, PositionService,
        StrategyService, StrategyTemplateService, UserService,
    },
    state::{AppServices, AppSettings, AppState},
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

type InMemorySession = (Uuid, DateTime<Utc>, bool);

#[derive(Clone, Default)]
struct InMemoryUserRepository {
    users: Arc<Mutex<HashMap<Uuid, User>>>,
    password_hashes: Arc<Mutex<HashMap<Uuid, String>>>,
    sessions: Arc<Mutex<HashMap<String, InMemorySession>>>,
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

#[derive(Clone, Default)]
struct InMemoryStrategyRepository {
    strategies: Arc<Mutex<HashMap<Uuid, Strategy>>>,
}

impl StrategyRepository for InMemoryStrategyRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<Strategy>, i64), RepositoryError>> {
        let strategies = self.strategies.clone();
        Box::pin(async move {
            let guard = strategies
                .lock()
                .expect("strategy repository lock poisoned");
            let mut items: Vec<_> = guard.values().cloned().collect();
            items.sort_by_key(|item| item.created_at);
            let total = items.len() as i64;
            let page = items
                .into_iter()
                .skip(usize::try_from(offset).unwrap_or(usize::MAX))
                .take(usize::try_from(limit).unwrap_or(0))
                .collect();
            Ok((page, total))
        })
    }

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<Strategy>, RepositoryError>> {
        let strategies = self.strategies.clone();
        Box::pin(async move {
            Ok(strategies
                .lock()
                .expect("strategy repository lock poisoned")
                .get(&id)
                .cloned())
        })
    }

    fn create(&self, strategy: Strategy) -> BoxFuture<'_, Result<Strategy, RepositoryError>> {
        let strategies = self.strategies.clone();
        Box::pin(async move {
            let mut guard = strategies
                .lock()
                .expect("strategy repository lock poisoned");
            if guard
                .values()
                .any(|existing| existing.name.eq_ignore_ascii_case(&strategy.name))
            {
                return Err(RepositoryError::Conflict);
            }
            guard.insert(strategy.id, strategy.clone());
            Ok(strategy)
        })
    }

    fn update(
        &self,
        id: Uuid,
        name: Option<String>,
        strategy_type: Option<String>,
        symbol: Option<String>,
        parameters: Option<Value>,
    ) -> BoxFuture<'_, Result<Option<Strategy>, RepositoryError>> {
        let strategies = self.strategies.clone();
        Box::pin(async move {
            let mut guard = strategies
                .lock()
                .expect("strategy repository lock poisoned");
            if let Some(name) = &name
                && guard
                    .values()
                    .any(|existing| existing.id != id && existing.name.eq_ignore_ascii_case(name))
            {
                return Err(RepositoryError::Conflict);
            }
            let Some(strategy) = guard.get_mut(&id) else {
                return Ok(None);
            };
            if let Some(name) = name {
                strategy.name = name;
            }
            if let Some(strategy_type) = strategy_type {
                strategy.strategy_type = strategy_type;
            }
            if let Some(symbol) = symbol {
                strategy.symbol = symbol;
            }
            if let Some(parameters) = parameters {
                strategy.parameters = parameters;
            }
            strategy.updated_at = Utc::now();
            Ok(Some(strategy.clone()))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        let strategies = self.strategies.clone();
        Box::pin(async move {
            Ok(strategies
                .lock()
                .expect("strategy repository lock poisoned")
                .remove(&id)
                .is_some())
        })
    }
}

#[derive(Clone, Default)]
struct InMemoryStrategyTemplateRepository {
    templates: Arc<Mutex<HashMap<Uuid, StrategyTemplate>>>,
}

impl StrategyTemplateRepository for InMemoryStrategyTemplateRepository {
    fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, Result<(Vec<StrategyTemplate>, i64), RepositoryError>> {
        let templates = self.templates.clone();
        Box::pin(async move {
            let guard = templates.lock().expect("template repository lock poisoned");
            let mut items: Vec<_> = guard.values().cloned().collect();
            items.sort_by_key(|item| item.created_at);
            let total = items.len() as i64;
            let page = items
                .into_iter()
                .skip(usize::try_from(offset).unwrap_or(usize::MAX))
                .take(usize::try_from(limit).unwrap_or(0))
                .collect();
            Ok((page, total))
        })
    }

    fn find_by_id(
        &self,
        id: Uuid,
    ) -> BoxFuture<'_, Result<Option<StrategyTemplate>, RepositoryError>> {
        let templates = self.templates.clone();
        Box::pin(async move {
            Ok(templates
                .lock()
                .expect("template repository lock poisoned")
                .get(&id)
                .cloned())
        })
    }

    fn create(
        &self,
        template: StrategyTemplate,
    ) -> BoxFuture<'_, Result<StrategyTemplate, RepositoryError>> {
        let templates = self.templates.clone();
        Box::pin(async move {
            let mut guard = templates.lock().expect("template repository lock poisoned");
            if guard
                .values()
                .any(|existing| existing.name.eq_ignore_ascii_case(&template.name))
            {
                return Err(RepositoryError::Conflict);
            }
            guard.insert(template.id, template.clone());
            Ok(template)
        })
    }

    fn update(
        &self,
        id: Uuid,
        name: Option<String>,
        strategy_type: Option<String>,
        default_parameters: Option<String>,
    ) -> BoxFuture<'_, Result<Option<StrategyTemplate>, RepositoryError>> {
        let templates = self.templates.clone();
        Box::pin(async move {
            let mut guard = templates.lock().expect("template repository lock poisoned");
            if let Some(name) = &name
                && guard
                    .values()
                    .any(|existing| existing.id != id && existing.name.eq_ignore_ascii_case(name))
            {
                return Err(RepositoryError::Conflict);
            }
            let Some(template) = guard.get_mut(&id) else {
                return Ok(None);
            };
            if let Some(name) = name {
                template.name = name;
            }
            if let Some(strategy_type) = strategy_type {
                template.strategy_type = strategy_type;
            }
            if let Some(default_parameters) = default_parameters {
                template.default_parameters = serde_json::from_str(&default_parameters)
                    .expect("default parameters must be valid JSON");
            }
            template.updated_at = Utc::now();
            Ok(Some(template.clone()))
        })
    }

    fn delete(&self, id: Uuid) -> BoxFuture<'_, Result<bool, RepositoryError>> {
        let templates = self.templates.clone();
        Box::pin(async move {
            Ok(templates
                .lock()
                .expect("template repository lock poisoned")
                .remove(&id)
                .is_some())
        })
    }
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
                price: Decimal::new(4431099, 2),
                change_percent: Decimal::new(-2752, 3),
                updated_at: Utc::now(),
            })
        })
    }

    fn klines(
        &self,
        _exchange: trade_core::models::market::ExchangeMarket,
        _symbol: String,
        _interval: KlineInterval,
        _limit: u32,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, AppError>> {
        Box::pin(async move {
            let open_time = chrono::DateTime::from_timestamp_millis(1_766_044_800_000)
                .expect("sample timestamp is valid");
            Ok(vec![ExchangeKline {
                open_time,
                open: Decimal::new(4431099, 2),
                high: Decimal::new(4440000, 2),
                low: Decimal::new(4420050, 2),
                close: Decimal::new(4435025, 2),
                volume: Decimal::new(123456789, 6),
            }])
        })
    }

    fn depth(
        &self,
        _exchange: trade_core::models::market::ExchangeMarket,
        symbol: String,
        _limit: u32,
    ) -> BoxFuture<'_, Result<ExchangeOrderBook, AppError>> {
        Box::pin(async move {
            let level = |price: i64, quantity: i64| ExchangeOrderBookLevel {
                price: Decimal::new(price, 2),
                quantity: Decimal::new(quantity, 6),
            };
            Ok(ExchangeOrderBook {
                exchange: "binance".to_owned(),
                symbol,
                last_update_id: 123456,
                bids: vec![level(4431099, 1234567), level(4431000, 500000)],
                asks: vec![level(4431101, 987654), level(4431200, 400000)],
                updated_at: Utc::now(),
            })
        })
    }
}

/// 返回固定币安合约仓位的数据源。
struct StubExchangeAccountSource;

impl ExchangeAccountSource for StubExchangeAccountSource {
    fn binance_positions(
        &self,
        api_key: String,
        _api_secret: String,
    ) -> BoxFuture<'_, Result<Vec<BinancePosition>, AppError>> {
        Box::pin(async move {
            if api_key == "invalid-key" {
                return Err(AppError::validation(
                    Some("api_key"),
                    trade_web::error::ValidationIssue::BinanceCredentialsInvalid,
                ));
            }
            Ok(vec![BinancePosition {
                symbol: "BTCUSDT".to_owned(),
                side: BinancePositionSide::Long,
                quantity: Decimal::new(1, 2),
                entry_price: Decimal::new(50000, 0),
                mark_price: Decimal::new(51000, 0),
                notional: Decimal::new(510, 0),
                unrealized_pnl: Decimal::new(10, 0),
                leverage: 20,
                liquidation_price: Decimal::ZERO,
                updated_at: Utc::now(),
            }])
        })
    }
}

/// 返回固定延迟探测结果的数据源。
struct StubLatencyProbe;

impl ExchangeLatencyProbe for StubLatencyProbe {
    fn probe(&self) -> BoxFuture<'_, ExchangeLatencyList> {
        Box::pin(async move {
            ExchangeLatencyList {
                items: vec![
                    ExchangeLatency {
                        exchange: "binance".to_owned(),
                        name: "币安 Binance".to_owned(),
                        reachable: true,
                        latency_ms: Some(42),
                        checked_at: Utc::now(),
                    },
                    ExchangeLatency {
                        exchange: "okx".to_owned(),
                        name: "OKX".to_owned(),
                        reachable: false,
                        latency_ms: None,
                        checked_at: Utc::now(),
                    },
                ],
                updated_at: Utc::now(),
            }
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
    let strategy_service = StrategyService::new(Arc::new(InMemoryStrategyRepository::default()));
    let strategy_template_service =
        StrategyTemplateService::new(Arc::new(InMemoryStrategyTemplateRepository::default()));
    let exchange_service = ExchangeService::with_sources(
        Arc::new(StubExchangeSource),
        Arc::new(StubLatencyProbe),
        Arc::new(StubExchangeAccountSource),
    );
    let backtest_service =
        BacktestService::stub(exchange_service.clone(), strategy_service.clone());
    let state = AppState::new(
        AppServices {
            user: user_service,
            auth: auth_service,
            market: market_service,
            exchange: exchange_service,
            position: position_service,
            order: order_service,
            strategy: strategy_service,
            strategy_template: strategy_template_service,
            backtest: backtest_service,
        },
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
    assert!(openapi["paths"]["/market/exchange/ticker"].is_object());
    assert!(openapi["paths"]["/market/exchange/klines"].is_object());
    assert!(openapi["paths"]["/market/exchange/depth"].is_object());
    assert!(openapi["paths"]["/market/exchange/latency"].is_object());
    assert!(openapi["paths"]["/strategies"].is_object());
    assert!(openapi["paths"]["/strategy-templates"].is_object());
    assert!(openapi["paths"]["/market/exchange/binance/positions"].is_object());
    assert!(openapi["paths"]["/positions"].is_object());
}

#[tokio::test]
/// 验证交易所行情默认返回币安 BTC/USDT，且非法交易代码会被本地化拒绝。
async fn exchange_ticker_defaults_to_binance_btc_usdt() {
    let (app, _) = test_app();

    // 交易所公开行情不需要 Token，供未登录页面默认展示。
    let (status, _, ticker) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/ticker",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ticker["symbol"], "BTC-USDT");

    // 省略 symbol 时使用默认交易对 BTC-USDT。
    let (status, _, ticker) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/ticker",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ticker["exchange"], "binance");
    assert_eq!(ticker["symbol"], "BTC-USDT");
    assert_eq!(ticker["price"], "44310.99");
    assert_eq!(ticker["change_percent"], "-2.752");

    // 显式传入的交易代码会被规范化后传递给数据源。
    let (status, _, ticker) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/ticker?symbol=%20btc-usdt%20",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ticker["symbol"], "BTC-USDT");

    // 非法交易代码返回 422 本地化文案。
    let (status, _, body) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/ticker?symbol=bad%20symbol",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_ERROR");
    assert_eq!(body["message"], "交易代码包含不支持的字符");
}

#[tokio::test]
/// 验证交易所 K 线默认返回币安 BTC/USDT 的 1 分钟序列，并拒绝越界数量。
async fn exchange_klines_defaults_to_binance_btc_usdt_one_minute() {
    let (app, _) = test_app();

    // 交易所公开 K 线不需要 Token，供未登录页面默认展示。
    let (status, _, series) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/klines",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(series["symbol"], "BTC-USDT");

    // 省略参数时使用 BTC-USDT、1m 和默认 limit。
    let (status, _, series) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/klines",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(series["exchange"], "binance");
    assert_eq!(series["symbol"], "BTC-USDT");
    assert_eq!(series["interval"], "1m");
    assert_eq!(series["items"][0]["open"], "44310.99");
    assert_eq!(series["items"][0]["close"], "44350.25");

    // 显式指定 5 分钟、1 小时周期都能正常返回。
    for interval in ["5m", "1h"] {
        let (status, _, series) = call(
            &app,
            Method::GET,
            &format!("/api/v1/market/exchange/klines?symbol=btc-usdt&interval={interval}&limit=60"),
            Some(API_TOKEN),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(series["symbol"], "BTC-USDT");
        assert_eq!(series["interval"], interval);
    }

    // 越界数量返回 422 本地化文案。
    let (status, _, body) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/klines?limit=0",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_ERROR");
    assert_eq!(body["message"], "K 线数量必须在 1 到 1000 之间");
}

#[tokio::test]
/// 验证交易所盘口默认返回币安 BTC/USDT 的 20 档快照，并拒绝非法档位。
async fn exchange_depth_defaults_to_binance_btc_usdt_twenty_levels() {
    let (app, _) = test_app();

    let (status, _, book) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/depth",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(book["exchange"], "binance");
    assert_eq!(book["symbol"], "BTC-USDT");
    assert_eq!(book["last_update_id"], 123456);
    assert_eq!(book["bids"][0]["price"], "44310.99");
    assert_eq!(book["asks"][0]["quantity"], "0.987654");

    let (status, _, _) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/depth?symbol=btc-usdt&limit=100",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, body) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/depth?limit=3",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_ERROR");
    assert_eq!(
        body["message"],
        "盘口档位仅支持 5、10、20、50、100、500、1000 或 5000"
    );
}

#[tokio::test]
/// 验证交易所网络延迟接口公开可读并返回各交易所探测结果。
async fn exchange_latency_lists_exchange_results() {
    let (app, _) = test_app();

    let (status, _, body) = call(
        &app,
        Method::GET,
        "/api/v1/market/exchange/latency",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("latency items is array");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["exchange"], "binance");
    assert_eq!(items[0]["reachable"], true);
    assert_eq!(items[0]["latency_ms"], 42);
    assert_eq!(items[1]["exchange"], "okx");
    assert_eq!(items[1]["reachable"], false);
    assert!(items[1]["latency_ms"].is_null());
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

#[tokio::test]
async fn session_users_are_scoped_to_own_resources() {
    let (app, seed_user_id) = test_app();

    let (status, _, registered) = call(
        &app,
        Method::POST,
        "/api/v1/auth/register",
        None,
        Some(json!({
            "name": "Bob",
            "email": "bob@example.com",
            "password": "correct horse battery staple"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let bob_id = registered["id"]
        .as_str()
        .expect("user id should be returned");

    let (status, _, login) = call(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({
            "email": "bob@example.com",
            "password": "correct horse battery staple"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session_token = login["token"].as_str().expect("token should be returned");
    let session = Some(session_token);
    let service = Some(API_TOKEN);

    // 会话用户不能管理行情报价。
    let (status, _, forbidden_quote) = call(
        &app,
        Method::POST,
        "/api/v1/market/quotes",
        session,
        Some(json!({
            "symbol": "AAPL",
            "name": "Apple",
            "price": "189.12",
            "change_percent": "1.25"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(forbidden_quote["code"], "FORBIDDEN");

    // 服务 Token 为种子用户创建持仓，会话用户不能代他人创建。
    let (status, _, seed_position) = call(
        &app,
        Method::POST,
        "/api/v1/positions",
        service,
        Some(json!({
            "user_id": seed_user_id.to_string(),
            "symbol": "MSFT",
            "quantity": 3,
            "avg_cost": "400"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let seed_position_id = seed_position["id"]
        .as_str()
        .expect("position id should be returned");

    let (status, _, forbidden_position) = call(
        &app,
        Method::POST,
        "/api/v1/positions",
        session,
        Some(json!({
            "user_id": seed_user_id.to_string(),
            "symbol": "AAPL",
            "quantity": 1,
            "avg_cost": "180"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(forbidden_position["code"], "FORBIDDEN");

    let (status, _, own_position) = call(
        &app,
        Method::POST,
        "/api/v1/positions",
        session,
        Some(json!({
            "user_id": bob_id,
            "symbol": "AAPL",
            "quantity": 2,
            "avg_cost": "180"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let own_position_id = own_position["id"]
        .as_str()
        .expect("position id should be returned");

    // 即使显式传入他人 user_id，会话用户列表仍被强制限定为本人。
    let (status, _, list) = call(
        &app,
        Method::GET,
        &format!("/api/v1/positions?user_id={seed_user_id}"),
        session,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["total"], 1);
    assert_eq!(list["items"][0]["user_id"], bob_id);

    let (status, _, forbidden_read) = call(
        &app,
        Method::GET,
        &format!("/api/v1/positions/{seed_position_id}"),
        session,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(forbidden_read["code"], "FORBIDDEN");

    let (status, _, updated) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/positions/{own_position_id}"),
        session,
        Some(json!({"quantity": 4})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["quantity"], 4);

    // 委托单同样按会话用户隔离。
    let (status, _, _) = call(
        &app,
        Method::POST,
        "/api/v1/orders",
        session,
        Some(json!({
            "user_id": seed_user_id.to_string(),
            "symbol": "AAPL",
            "side": "buy",
            "quantity": 1,
            "price": "189.12"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, own_order) = call(
        &app,
        Method::POST,
        "/api/v1/orders",
        session,
        Some(json!({
            "user_id": bob_id,
            "symbol": "AAPL",
            "side": "buy",
            "quantity": 1,
            "price": "189.12"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(own_order["user_id"], bob_id);

    let (status, _, orders) = call(
        &app,
        Method::GET,
        &format!("/api/v1/orders?user_id={seed_user_id}"),
        session,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(orders["total"], 1);
    assert_eq!(orders["items"][0]["user_id"], bob_id);
}

#[tokio::test]
/// 验证策略配置的新增、分页查询、更新、删除、冲突与校验行为。
async fn strategy_config_lifecycle() {
    let (app, _) = test_app();

    let (status, _, _) = call(&app, Method::GET, "/api/v1/strategies", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let create = json!({
        "name": "均线交叉",
        "strategy_type": "MA_Cross",
        "symbol": "BTC/USDT",
        "parameters": {"fast": 5, "slow": 20}
    });
    let (status, _, created) = call(
        &app,
        Method::POST,
        "/api/v1/strategies",
        Some(API_TOKEN),
        Some(create),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = created["id"].as_str().expect("strategy id").to_owned();
    assert_eq!(created["name"], "均线交叉");
    assert_eq!(created["strategy_type"], "MA_CROSS");
    assert_eq!(created["symbol"], "BTC/USDT");
    assert_eq!(created["parameters"]["fast"], 5);

    let (status, _, page) = call(
        &app,
        Method::GET,
        "/api/v1/strategies?page=1&page_size=10",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["id"], id);

    let (status, _, conflict) = call(
        &app,
        Method::POST,
        "/api/v1/strategies",
        Some(API_TOKEN),
        Some(json!({
            "name": "均线交叉",
            "strategy_type": "MA_CROSS",
            "symbol": "BTC/USDT",
            "parameters": {}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["code"], "STRATEGY_CONFLICT");

    let (status, _, invalid) = call(
        &app,
        Method::POST,
        "/api/v1/strategies",
        Some(API_TOKEN),
        Some(json!({
            "name": "坏参数",
            "strategy_type": "GRID",
            "symbol": "BTC/USDT",
            "parameters": [1, 2, 3]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(invalid["code"], "VALIDATION_ERROR");

    let (status, _, updated) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/strategies/{id}"),
        Some(API_TOKEN),
        Some(json!({
            "name": "均线交叉 V2",
            "symbol": "ETH/USDT",
            "parameters": {"fast": 10, "slow": 30}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "均线交叉 V2");
    assert_eq!(updated["symbol"], "ETH/USDT");
    assert_eq!(updated["parameters"]["fast"], 10);

    let (status, _, empty) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/strategies/{id}"),
        Some(API_TOKEN),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(empty["code"], "VALIDATION_ERROR");

    let (status, _, bad_id) = call(
        &app,
        Method::GET,
        "/api/v1/strategies/not-a-uuid",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad_id["field"], "id");

    let (status, _, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/strategies/{id}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, missing) = call(
        &app,
        Method::GET,
        &format!("/api/v1/strategies/{id}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["code"], "STRATEGY_NOT_FOUND");
}

#[tokio::test]
/// 验证策略模板的新增、分页、更新、删除、冲突与校验行为。
async fn strategy_template_lifecycle() {
    let (app, _) = test_app();

    let (status, _, _) = call(&app, Method::GET, "/api/v1/strategy-templates", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, created) = call(
        &app,
        Method::POST,
        "/api/v1/strategy-templates",
        Some(API_TOKEN),
        Some(json!({
            "name": "双均线模板",
            "strategy_type": "MA_Cross",
            "default_parameters": {"fast": 5, "slow": 20}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = created["id"].as_str().expect("template id").to_owned();
    assert_eq!(created["strategy_type"], "MA_CROSS");
    assert_eq!(created["default_parameters"]["slow"], 20);

    let (status, _, page) = call(
        &app,
        Method::GET,
        "/api/v1/strategy-templates?page=1&page_size=10",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["total"], 1);

    let (status, _, conflict) = call(
        &app,
        Method::POST,
        "/api/v1/strategy-templates",
        Some(API_TOKEN),
        Some(json!({
            "name": "双均线模板",
            "strategy_type": "MA_CROSS",
            "default_parameters": {}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["code"], "STRATEGY_TEMPLATE_CONFLICT");

    let (status, _, invalid) = call(
        &app,
        Method::POST,
        "/api/v1/strategy-templates",
        Some(API_TOKEN),
        Some(json!({
            "name": "坏参数模板",
            "strategy_type": "GRID",
            "default_parameters": "not-object"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(invalid["code"], "VALIDATION_ERROR");

    let (status, _, updated) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/strategy-templates/{id}"),
        Some(API_TOKEN),
        Some(json!({
            "name": "双均线模板 V2",
            "default_parameters": {"fast": 10, "slow": 30}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "双均线模板 V2");
    assert_eq!(updated["default_parameters"]["fast"], 10);

    let (status, _, empty) = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/strategy-templates/{id}"),
        Some(API_TOKEN),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(empty["code"], "VALIDATION_ERROR");

    let (status, _, bad_id) = call(
        &app,
        Method::GET,
        "/api/v1/strategy-templates/not-a-uuid",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad_id["field"], "id");

    let (status, _, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/strategy-templates/{id}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, missing) = call(
        &app,
        Method::GET,
        &format!("/api/v1/strategy-templates/{id}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["code"], "STRATEGY_TEMPLATE_NOT_FOUND");
}

#[tokio::test]
/// 验证币安账户仓位查询的鉴权、校验、成功与上游凭证错误映射。
async fn binance_account_positions_endpoint() {
    let (app, _) = test_app();

    let (status, _, _) = call(
        &app,
        Method::POST,
        "/api/v1/market/exchange/binance/positions",
        None,
        Some(json!({"api_key": "key", "api_secret": "secret"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, invalid) = call(
        &app,
        Method::POST,
        "/api/v1/market/exchange/binance/positions",
        Some(API_TOKEN),
        Some(json!({"api_key": "  ", "api_secret": "secret"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(invalid["field"], "api_key");

    let (status, _, list) = call(
        &app,
        Method::POST,
        "/api/v1/market/exchange/binance/positions",
        Some(API_TOKEN),
        Some(json!({"api_key": "good-key", "api_secret": "secret"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["exchange"], "binance");
    assert_eq!(
        list["positions"].as_array().expect("positions array").len(),
        1
    );
    assert_eq!(list["positions"][0]["symbol"], "BTCUSDT");
    assert_eq!(list["positions"][0]["side"], "long");
    assert_eq!(list["total_notional"], "510");
    assert_eq!(list["total_unrealized_pnl"], "10");

    let (status, _, denied) = call(
        &app,
        Method::POST,
        "/api/v1/market/exchange/binance/positions",
        Some(API_TOKEN),
        Some(json!({"api_key": "invalid-key", "api_secret": "secret"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(denied["code"], "VALIDATION_ERROR");
    assert_eq!(denied["field"], "api_key");
}
