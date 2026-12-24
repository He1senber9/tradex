//! 集成测试共享的内存仓储与测试辅助实现。
//!
//! 这些替身只模拟仓储 trait 的可观察契约，不访问外部网络或数据库；真实
//! PostgreSQL 行为由 PostgreSQL 契约测试单独覆盖。

#![allow(dead_code)]

pub mod contract;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use uuid::Uuid;

use trade_web::{
    health::ReadinessCheck,
    models::{
        auth::UserSession,
        backtest::BacktestRun,
        market::{ExchangeKline, MarketQuote},
        order::Order,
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

#[derive(Clone, Default)]
/// 始终报告依赖可用的测试就绪检查器。
pub struct ReadyCheck;

impl ReadinessCheck for ReadyCheck {
    fn check(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Clone, Default)]
/// 始终报告依赖不可用的测试就绪检查器。
pub struct NotReadyCheck;

impl ReadinessCheck for NotReadyCheck {
    fn check(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("database unavailable".to_owned()) })
    }
}

type InMemorySession = (Uuid, DateTime<Utc>, bool);

#[derive(Clone, Default)]
/// 线程安全的内存用户仓储，用于隔离测试环境。
pub struct InMemoryUserRepository {
    /// 使用互斥锁模拟仓储的共享可变状态。
    users: Arc<Mutex<HashMap<Uuid, User>>>,
    /// 保存注册用户密码哈希，验证仓储契约不会丢失凭据。
    password_hashes: Arc<Mutex<HashMap<Uuid, String>>>,
    /// 令牌哈希到 `(用户 ID, 过期时间, 是否撤销)` 的内存会话表。
    sessions: Arc<Mutex<HashMap<String, InMemorySession>>>,
}

impl InMemoryUserRepository {
    /// 直接写入一条用户记录，供集成测试预置数据。
    pub fn seed(&self, user: User) {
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
                .find(|user| user.email.eq_ignore_ascii_case(&email))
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
            if guard
                .values()
                .any(|existing| existing.email.eq_ignore_ascii_case(&user.email))
            {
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
            if guard
                .values()
                .any(|existing| existing.email.eq_ignore_ascii_case(&user.email))
            {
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
        update: UserUpdate,
    ) -> BoxFuture<'_, Result<Option<User>, RepositoryError>> {
        let UserUpdate { name, email } = update;
        let users = self.users.clone();
        Box::pin(async move {
            let mut guard = users.lock().expect("user repository lock poisoned");
            // 更新邮箱时排除当前用户，否则未修改邮箱也会被误判为冲突。
            if guard.values().any(|existing| {
                existing.id != id
                    && email
                        .as_ref()
                        .is_some_and(|email| existing.email.eq_ignore_ascii_case(email))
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
pub struct InMemoryMarketRepository {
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
            items.sort_by(|left, right| {
                left.symbol
                    .cmp(&right.symbol)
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
        update: MarketQuoteUpdate,
    ) -> BoxFuture<'_, Result<Option<MarketQuote>, RepositoryError>> {
        let MarketQuoteUpdate {
            name,
            price,
            change_percent,
        } = update;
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
pub struct InMemoryPositionRepository {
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
        update: PositionUpdate,
    ) -> BoxFuture<'_, Result<Option<Position>, RepositoryError>> {
        let PositionUpdate { quantity, avg_cost } = update;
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
pub struct InMemoryOrderRepository {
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
        update: OrderStatusUpdate,
    ) -> BoxFuture<'_, Result<Option<Order>, RepositoryError>> {
        let orders = self.orders.clone();
        Box::pin(async move {
            let mut guard = orders.lock().expect("order repository lock poisoned");
            let Some(order) = guard.get_mut(&id) else {
                return Ok(None);
            };
            order.status = update.status;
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
pub struct InMemoryStrategyRepository {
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
        update: StrategyUpdate,
    ) -> BoxFuture<'_, Result<Option<Strategy>, RepositoryError>> {
        let StrategyUpdate {
            name,
            strategy_type,
            symbol,
            parameters,
        } = update;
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
pub struct InMemoryStrategyTemplateRepository {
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
        update: StrategyTemplateUpdate,
    ) -> BoxFuture<'_, Result<Option<StrategyTemplate>, RepositoryError>> {
        let StrategyTemplateUpdate {
            name,
            strategy_type,
            default_parameters,
        } = update;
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

#[derive(Clone)]
struct CachedKline {
    exchange: String,
    symbol: String,
    interval: String,
    kline: ExchangeKline,
}

#[derive(Clone, Default)]
/// 线程安全的内存回测仓储，用于 API 与仓储契约测试。
pub struct InMemoryBacktestRepository {
    klines: Arc<Mutex<Vec<CachedKline>>>,
    runs: Arc<Mutex<Vec<BacktestRun>>>,
}

impl BacktestRepository for InMemoryBacktestRepository {
    fn load_klines(
        &self,
        exchange: String,
        symbol: String,
        interval: String,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, RepositoryError>> {
        let klines = self.klines.clone();
        Box::pin(async move {
            let mut rows: Vec<ExchangeKline> = klines
                .lock()
                .expect("backtest kline cache lock poisoned")
                .iter()
                .filter(|entry| {
                    entry.exchange == exchange
                        && entry.symbol == symbol
                        && entry.interval == interval
                        && entry.kline.open_time >= start
                        && entry.kline.open_time <= end
                })
                .map(|entry| entry.kline.clone())
                .collect();
            rows.sort_by_key(|kline| kline.open_time);
            Ok(rows)
        })
    }

    fn save_klines(
        &self,
        exchange: String,
        symbol: String,
        interval: String,
        klines: Vec<ExchangeKline>,
    ) -> BoxFuture<'_, Result<(), RepositoryError>> {
        let cache = self.klines.clone();
        Box::pin(async move {
            let mut guard = cache.lock().expect("backtest kline cache lock poisoned");
            for kline in klines {
                if let Some(existing) = guard.iter_mut().find(|entry| {
                    entry.exchange == exchange
                        && entry.symbol == symbol
                        && entry.interval == interval
                        && entry.kline.open_time == kline.open_time
                }) {
                    existing.kline = kline;
                } else {
                    guard.push(CachedKline {
                        exchange: exchange.clone(),
                        symbol: symbol.clone(),
                        interval: interval.clone(),
                        kline,
                    });
                }
            }
            Ok(())
        })
    }

    fn save_run(&self, run: BacktestRun) -> BoxFuture<'_, Result<(), RepositoryError>> {
        let runs = self.runs.clone();
        Box::pin(async move {
            runs.lock().expect("backtest run lock poisoned").push(run);
            Ok(())
        })
    }

    fn list(
        &self,
        limit: i64,
        offset: i64,
        strategy_id: Option<Uuid>,
    ) -> BoxFuture<'_, Result<(Vec<BacktestRun>, i64), RepositoryError>> {
        let runs = self.runs.clone();
        Box::pin(async move {
            let guard = runs.lock().expect("backtest run lock poisoned");
            let mut items: Vec<BacktestRun> = guard
                .iter()
                .filter(|run| strategy_id.is_none_or(|id| run.strategy_id == id))
                .cloned()
                .collect();
            items.sort_by(|left, right| {
                right
                    .created_at
                    .cmp(&left.created_at)
                    .then_with(|| right.id.cmp(&left.id))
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

    fn find_by_id(&self, id: Uuid) -> BoxFuture<'_, Result<Option<BacktestRun>, RepositoryError>> {
        let runs = self.runs.clone();
        Box::pin(async move {
            Ok(runs
                .lock()
                .expect("backtest run lock poisoned")
                .iter()
                .find(|run| run.id == id)
                .cloned())
        })
    }
}
