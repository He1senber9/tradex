//! 策略回测历史 API 的进程内路由集成测试。
//!
//! 测试通过内存仓储与固定行情源替换 PostgreSQL 和外部交易所，验证回测执行、
//! 历史分页/过滤/详情、鉴权、校验和错误本地化契约。

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use chrono::{DateTime, Duration, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

use trade_web::{
    app,
    error::AppError,
    models::market::{ExchangeKline, ExchangeOrderBook, ExchangeTicker, KlineInterval},
    repository::MarketQuoteRepository,
    services::{
        AuthService, BacktestService, ExchangeMarketSource, ExchangeService, MarketQuoteService,
        OrderService, PositionService, StrategyService, StrategyTemplateService, UserService,
    },
    state::{AppServices, AppSettings, AppState},
};

const API_TOKEN: &str = "test-token-with-at-least-32-characters";

mod common;

use common::{
    InMemoryMarketRepository, InMemoryOrderRepository, InMemoryPositionRepository,
    InMemoryStrategyRepository, InMemoryStrategyTemplateRepository, InMemoryUserRepository,
    ReadyCheck,
};

/// 返回固定 K 线序列的数据源，避免测试访问外部网络。
struct StubExchangeSource;

impl ExchangeMarketSource for StubExchangeSource {
    fn ticker(
        &self,
        _exchange: trade_web::models::market::ExchangeMarket,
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
        _exchange: trade_web::models::market::ExchangeMarket,
        _symbol: String,
        _interval: KlineInterval,
        _limit: u32,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, AppError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn depth(
        &self,
        _exchange: trade_web::models::market::ExchangeMarket,
        symbol: String,
        _limit: u32,
    ) -> BoxFuture<'_, Result<ExchangeOrderBook, AppError>> {
        Box::pin(async move {
            Ok(ExchangeOrderBook {
                exchange: "binance".to_owned(),
                symbol,
                last_update_id: 1,
                bids: Vec::new(),
                asks: Vec::new(),
                updated_at: Utc::now(),
            })
        })
    }

    fn historical_klines(
        &self,
        _symbol: String,
        interval: KlineInterval,
        start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, AppError>> {
        Box::pin(async move {
            let step = match interval {
                KlineInterval::OneDay => Duration::days(1),
                _ => Duration::hours(1),
            };
            let closes = [100_i64, 102, 105, 103, 108, 110];
            Ok(closes
                .iter()
                .enumerate()
                .map(|(index, close)| ExchangeKline {
                    open_time: start + step * i32::try_from(index).unwrap_or(0),
                    open: Decimal::new(*close - 1, 0),
                    high: Decimal::new(*close + 1, 0),
                    low: Decimal::new(*close - 2, 0),
                    close: Decimal::new(*close, 0),
                    volume: Decimal::new(1000, 0),
                })
                .collect())
        })
    }
}

fn test_app() -> Router {
    let user_repository = Arc::new(InMemoryUserRepository::default());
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
    let exchange_service = ExchangeService::new(Arc::new(StubExchangeSource));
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
    app(state)
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    call_with_language(app, method, uri, token, body, None).await
}

async fn call_with_language(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    accept_language: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Some(language) = accept_language {
        builder = builder.header(header::ACCEPT_LANGUAGE, language);
    }
    if let Some(body) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        let request = builder
            .body(Body::from(body.to_string()))
            .expect("valid JSON test request");
        return finish(app, request).await;
    }
    let request = builder.body(Body::empty()).expect("valid test request");
    finish(app, request).await
}

async fn finish(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, Value) {
    let response = app
        .clone()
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

async fn create_strategy(app: &Router, name: &str) -> String {
    let (status, _, body) = call(
        app,
        Method::POST,
        "/api/v1/strategies",
        Some(API_TOKEN),
        Some(json!({
            "name": name,
            "strategy_type": "MA_CROSS",
            "symbol": "BTC/USDT",
            "parameters": { "fast": 2, "slow": 3 }
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "strategy create failed: {body}"
    );
    body["id"].as_str().expect("strategy id").to_owned()
}

fn backtest_request(strategy_id: &str) -> Value {
    json!({
        "strategy_id": strategy_id,
        "interval": "1h",
        "start_time": "2026-01-01T00:00:00Z",
        "end_time": "2026-01-01T06:00:00Z",
        "initial_capital": "10000",
        "fee_rate": "0.001",
        "slippage_rate": "0.0005",
        "position_ratio": "1"
    })
}

#[tokio::test]
async fn backtest_history_round_trip_filters_and_paginates() {
    let app = test_app();
    let strategy_a = create_strategy(&app, "MA Strategy A").await;
    let strategy_b = create_strategy(&app, "MA Strategy B").await;

    let (status, _, run_a) = call(
        &app,
        Method::POST,
        "/api/v1/backtests",
        Some(API_TOKEN),
        Some(backtest_request(&strategy_a)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "backtest A failed: {run_a}");
    let run_a_id = run_a["id"].as_str().expect("run id").to_owned();
    assert_eq!(run_a["strategy_id"], strategy_a);
    assert!(run_a["trades"].is_array());
    assert!(run_a["equity"].is_array());

    let (status, _, run_b) = call(
        &app,
        Method::POST,
        "/api/v1/backtests",
        Some(API_TOKEN),
        Some(backtest_request(&strategy_b)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "backtest B failed: {run_b}");
    let run_b_id = run_b["id"].as_str().expect("run id").to_owned();

    // 默认分页按创建时间倒序返回摘要，不内联 trades/equity。
    let (status, _, page) = call(
        &app,
        Method::GET,
        "/api/v1/backtests",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["page"], 1);
    assert_eq!(page["page_size"], 20);
    assert_eq!(page["total"], 2);
    let items = page["items"].as_array().expect("items array");
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item.get("trades").is_none()));
    assert!(items.iter().all(|item| item.get("equity").is_none()));
    assert!(
        items
            .iter()
            .all(|item| item["metrics"]["final_equity"].is_string())
    );
    let mut expected_ids = [
        (run_a["created_at"].as_str().unwrap(), run_a_id.as_str()),
        (run_b["created_at"].as_str().unwrap(), run_b_id.as_str()),
    ];
    expected_ids.sort_by(|left, right| right.0.cmp(left.0).then_with(|| right.1.cmp(left.1)));
    let actual_ids: Vec<&str> = items
        .iter()
        .map(|item| item["id"].as_str().expect("summary id"))
        .collect();
    assert_eq!(
        actual_ids,
        expected_ids.iter().map(|(_, id)| *id).collect::<Vec<_>>()
    );

    // 按 strategy_id 过滤。
    let (status, _, filtered) = call(
        &app,
        Method::GET,
        &format!("/api/v1/backtests?strategy_id={strategy_a}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(filtered["total"], 1);
    assert_eq!(filtered["items"][0]["id"], run_a_id);

    // 分页。
    let (status, _, second_page) = call(
        &app,
        Method::GET,
        "/api/v1/backtests?page=2&page_size=1",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second_page["total"], 2);
    assert_eq!(second_page["items"].as_array().unwrap().len(), 1);
    assert_eq!(second_page["items"][0]["id"], expected_ids[1].1);

    // 详情返回完整结果。
    let (status, _, detail) = call(
        &app,
        Method::GET,
        &format!("/api/v1/backtests/{run_a_id}"),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail, run_a);
}

#[tokio::test]
async fn backtest_history_validates_ids_and_localizes_errors() {
    let app = test_app();

    let (status, _, body) = call(
        &app,
        Method::GET,
        &format!("/api/v1/backtests/{}", Uuid::new_v4()),
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "BACKTEST_NOT_FOUND");

    let (status, headers, body) = call_with_language(
        &app,
        Method::GET,
        &format!("/api/v1/backtests/{}", Uuid::new_v4()),
        Some(API_TOKEN),
        None,
        Some("en-US"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["message"], "backtest not found");
    assert_eq!(headers.get(header::CONTENT_LANGUAGE).unwrap(), "en-US");

    let (status, _, body) = call_with_language(
        &app,
        Method::GET,
        "/api/v1/backtests/not-a-uuid",
        Some(API_TOKEN),
        None,
        Some("en-US"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_ERROR");
    assert_eq!(body["field"], "id");
    assert_eq!(body["message"], "backtest id must be a valid UUID");

    for (uri, field) in [
        ("/api/v1/backtests?page=0", "page"),
        ("/api/v1/backtests?page_size=101", "page_size"),
    ] {
        let (status, _, body) = call(&app, Method::GET, uri, Some(API_TOKEN), None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "uri={uri}");
        assert_eq!(body["code"], "VALIDATION_ERROR");
        assert_eq!(body["field"], field);
    }

    let (status, _, body) = call(
        &app,
        Method::GET,
        "/api/v1/backtests?strategy_id=bad",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_ERROR");

    let (status, _, _) = call(
        &app,
        Method::GET,
        "/api/v1/backtests?unknown=1",
        Some(API_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn backtest_history_requires_authentication_and_documents_openapi() {
    let app = test_app();
    let id = Uuid::new_v4();

    for uri in [
        "/api/v1/backtests".to_owned(),
        format!("/api/v1/backtests/{id}"),
    ] {
        let (status, _, _) = call(&app, Method::GET, &uri, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _, _) = call(&app, Method::GET, &uri, Some("invalid-token"), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // 用户会话令牌与共享服务令牌一样可以读取回测历史。
    let (status, _, _) = call(
        &app,
        Method::POST,
        "/api/v1/auth/register",
        None,
        Some(json!({
            "name": "History Reader",
            "email": "history@example.com",
            "password": "correct horse battery staple"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _, login) = call(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({
            "email": "history@example.com",
            "password": "correct horse battery staple"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session = login["token"].as_str().expect("session token");
    let (status, _, page) = call(&app, Method::GET, "/api/v1/backtests", Some(session), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["total"], 0);

    let (status, _, spec) = call(&app, Method::GET, "/openapi.json", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(spec["paths"]["/backtests"]["get"].is_object());
    assert!(spec["paths"]["/backtests"]["post"].is_object());
    assert!(spec["paths"]["/backtests/{id}"]["get"].is_object());
    assert!(spec["components"]["schemas"]["BacktestPage"].is_object());
    assert!(spec["components"]["schemas"]["BacktestSummary"].is_object());
    assert!(spec["components"]["schemas"]["BacktestResponse"].is_object());
}
