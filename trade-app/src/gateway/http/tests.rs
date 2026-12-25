use std::{
    io::{Read, Write},
    net::TcpListener,
    thread::{self, JoinHandle},
};

use uuid::Uuid;

use trade_contract::models::{
    auth::LoginRequest, binance::BinanceAccountPositionsRequest, market::CreateMarketQuoteRequest,
    position::CreatePositionRequest,
};
use trade_domain::models::market::{ExchangeMarket, KlineInterval};

use crate::gateway::{
    AuthGateway, BacktestGateway, GatewayError, HttpGateway, MarketGateway, OrderGateway,
    PositionGateway, StrategyGateway, StrategyTemplateGateway,
};

/// 启动只响应一次的本地 HTTP 服务，返回服务地址和捕获到的完整请求文本。
fn serve_once(
    status_line: &'static str,
    content_type: &'static str,
    body: &'static str,
) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
    let addr = listener.local_addr().expect("listener address");
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept test connection");
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        loop {
            let read = stream.read(&mut buffer).expect("read test request");
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
            let text = String::from_utf8_lossy(&request);
            if let Some(index) = text.find("\r\n\r\n") {
                let content_length = text[..index]
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                if request.len() >= index + 4 + content_length {
                    break;
                }
            }
        }

        let response = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream
            .write_all(response.as_bytes())
            .expect("write test response");
        String::from_utf8_lossy(&request).into_owned()
    });
    (format!("http://{addr}"), handle)
}

fn gateway(base_url: String, token: &str) -> HttpGateway {
    HttpGateway::new(base_url, token.to_owned()).expect("build gateway")
}

#[test]
fn normalizes_trailing_slash_and_api_prefix_in_base_url() {
    let body = r#"{"items":[],"page":1,"page_size":10,"total":0}"#;

    // 末尾多写斜杠时仍然只拼出一层 /api/v1。
    let (base_url, handle) = serve_once("200 OK", "application/json", body);
    gateway(format!("{base_url}/"), "secret-token")
        .list_market_quotes(1, 10)
        .expect("list market quotes succeeds");
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("GET /api/v1/market/quotes?page=1&page_size=10 HTTP/1.1"));

    // 把 /api/v1 写进服务地址时不能拼出 /api/v1/api/v1。
    let (base_url, handle) = serve_once("200 OK", "application/json", body);
    gateway(format!("{base_url}/api/v1"), "secret-token")
        .list_market_quotes(1, 10)
        .expect("list market quotes succeeds");
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("GET /api/v1/market/quotes?page=1&page_size=10 HTTP/1.1"));
    assert!(!request.contains("/api/v1/api/v1"));
}

#[test]
fn exchange_ticker_requests_default_pair_and_parses_snapshot() {
    let body = r#"{"exchange":"binance","symbol":"BTC-USDT","price":"44310.99","change_percent":"-2.752","updated_at":"2026-12-18T08:00:00Z"}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", body);

    let ticker = gateway(base_url, "secret-token")
        .exchange_ticker(ExchangeMarket::Binance, "BTC-USDT")
        .expect("exchange ticker succeeds");

    assert_eq!(ticker.exchange, "binance");
    assert_eq!(ticker.symbol, "BTC-USDT");
    assert_eq!(ticker.price.to_string(), "44310.99");
    assert_eq!(ticker.change_percent.to_string(), "-2.752");

    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with(
        "GET /api/v1/market/exchange/ticker?exchange=binance&symbol=BTC-USDT HTTP/1.1"
    ));
}

#[test]
fn exchange_klines_passes_interval_and_limit_and_parses_series() {
    let body = r#"{"exchange":"binance","symbol":"BTC-USDT","interval":"5m","items":[{"open_time":"2026-12-18T08:00:00Z","open":"44310.99","high":"44400","low":"44200.5","close":"44350.25","volume":"123.456789"}],"updated_at":"2026-12-18T08:01:00Z"}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", body);

    let series = gateway(base_url, "secret-token")
        .exchange_klines(
            ExchangeMarket::Binance,
            "BTC-USDT",
            KlineInterval::FiveMinutes,
            60,
        )
        .expect("exchange klines succeeds");

    assert_eq!(series.exchange, "binance");
    assert_eq!(series.symbol, "BTC-USDT");
    assert_eq!(series.interval, KlineInterval::FiveMinutes);
    assert_eq!(series.items.len(), 1);
    assert_eq!(series.items[0].close.to_string(), "44350.25");

    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with(
        "GET /api/v1/market/exchange/klines?exchange=binance&symbol=BTC-USDT&interval=5m&limit=60 HTTP/1.1"
    ));
}

#[test]
fn maps_unauthorized_and_business_errors() {
    let body = r#"{"code":"VALIDATION_ERROR","message":"名称不能为空","field":"name"}"#;
    let (base_url, handle) = serve_once("422 Unprocessable Entity", "application/json", body);

    let error = gateway(base_url, "secret-token")
        .list_market_quotes(1, 10)
        .expect_err("422 should fail");
    assert!(matches!(
        error,
        GatewayError::Api { ref code, ref message }
            if code == "VALIDATION_ERROR" && message == "名称不能为空"
    ));
    handle.join().expect("mock server finished");

    let (base_url, handle) = serve_once("401 Unauthorized", "application/json", "{}");
    let error = gateway(base_url, "wrong-token")
        .list_market_quotes(1, 10)
        .expect_err("401 should fail");
    assert!(matches!(error, GatewayError::Unauthorized));
    handle.join().expect("mock server finished");
}

#[test]
fn rejects_base_url_without_http_scheme() {
    assert!(HttpGateway::new("localhost:3000".to_owned(), "token".to_owned()).is_err());
    assert!(HttpGateway::new("https://".to_owned(), "token".to_owned()).is_err());
    assert!(HttpGateway::new("http://localhost:3000/".to_owned(), "token".to_owned()).is_ok());
    // 服务地址带 API 版本前缀也算合法，由网关统一剔除。
    assert!(
        HttpGateway::new(
            "http://localhost:3000/api/v1".to_owned(),
            "token".to_owned()
        )
        .is_ok()
    );
}

#[test]
fn market_and_position_requests_use_expected_paths_and_payloads() {
    let body = r#"{"items":[],"page":1,"page_size":10,"total":0}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", body);
    gateway(base_url, "secret-token")
        .list_market_quotes(1, 10)
        .expect("list market quotes succeeds");
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("GET /api/v1/market/quotes?page=1&page_size=10 HTTP/1.1"));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer secret-token")
    );

    let body = r#"{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","symbol":"AAPL","name":"Apple","price":"189.12","change_percent":"1.25","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
    let (base_url, handle) = serve_once("201 Created", "application/json", body);
    let quote = gateway(base_url, "secret-token")
        .create_market_quote(CreateMarketQuoteRequest {
            symbol: "AAPL".to_owned(),
            name: "Apple".to_owned(),
            price: rust_decimal::Decimal::new(18912, 2),
            change_percent: rust_decimal::Decimal::new(125, 2),
        })
        .expect("create market quote succeeds");
    assert_eq!(quote.symbol, "AAPL");
    assert_eq!(quote.price, rust_decimal::Decimal::new(18912, 2));
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("POST /api/v1/market/quotes HTTP/1.1"));
    assert!(request.contains(r#""price":"189.12""#));
    assert!(request.contains(r#""change_percent":"1.25""#));

    let body = r#"{"items":[],"page":1,"page_size":10,"total":0}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", body);
    gateway(base_url, "secret-token")
        .list_positions(1, 10, Some(Uuid::nil()))
        .expect("list positions succeeds");
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with(
            "GET /api/v1/positions?page=1&page_size=10&user_id=00000000-0000-0000-0000-000000000000 HTTP/1.1"
        ));

    let body = r#"{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","user_id":"00000000-0000-0000-0000-000000000000","symbol":"AAPL","quantity":10,"avg_cost":"180.25","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
    let (base_url, handle) = serve_once("201 Created", "application/json", body);
    let position = gateway(base_url, "secret-token")
        .create_position(CreatePositionRequest {
            user_id: Uuid::nil(),
            symbol: "AAPL".to_owned(),
            quantity: 10,
            avg_cost: rust_decimal::Decimal::new(18025, 2),
        })
        .expect("create position succeeds");
    assert_eq!(position.quantity, 10);
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("POST /api/v1/positions HTTP/1.1"));
    assert!(request.contains(r#""avg_cost":"180.25""#));
}

#[test]
fn list_orders_uses_expected_path() {
    let body = r#"{"items":[{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","user_id":"00000000-0000-0000-0000-000000000000","symbol":"BTC-USDT","side":"buy","quantity":2,"price":"44310.99","status":"pending","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}],"page":1,"page_size":20,"total":1}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", body);

    let page = gateway(base_url, "secret-token")
        .list_orders(1, 20, None)
        .expect("list orders succeeds");

    assert_eq!(page.page, 1);
    assert_eq!(page.page_size, 20);
    assert_eq!(page.total, 1);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].symbol, "BTC-USDT");

    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("GET /api/v1/orders?page=1&page_size=20 HTTP/1.1"));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer secret-token")
    );

    // 当前委托只查询待成交状态，避免首屏被历史委托占满。
    let (base_url, handle) = serve_once("200 OK", "application/json", body);
    gateway(base_url, "secret-token")
        .list_orders(
            1,
            20,
            Some(trade_domain::models::order::OrderStatus::Pending),
        )
        .expect("list pending orders succeeds");
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("GET /api/v1/orders?page=1&page_size=20&status=pending HTTP/1.1"));
}

#[test]
fn binance_positions_posts_credentials_and_parses_response() {
    let body = r#"{"exchange":"binance","positions":[{"symbol":"BTCUSDT","side":"long","quantity":"0.01","entry_price":"50000","mark_price":"51000","notional":"510","unrealized_pnl":"10","leverage":20,"liquidation_price":"0","updated_at":"2026-12-19T08:00:00Z"}],"total_notional":"510","total_unrealized_pnl":"10","updated_at":"2026-12-19T08:00:00Z"}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", body);

    let list = gateway(base_url, "secret-token")
        .binance_positions(BinanceAccountPositionsRequest {
            api_key: "binance-key".to_owned(),
            api_secret: "binance-secret".to_owned(),
        })
        .expect("binance positions succeed");

    assert_eq!(list.positions.len(), 1);
    assert_eq!(list.positions[0].symbol, "BTCUSDT");
    assert_eq!(list.total_unrealized_pnl.to_string(), "10");

    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("POST /api/v1/market/exchange/binance/positions HTTP/1.1"));
    assert!(request.contains(r#""api_key":"binance-key""#));
    assert!(request.contains(r#""api_secret":"binance-secret""#));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer secret-token")
    );
}

#[test]
fn login_posts_credentials_without_bearer_token() {
    let body = r#"{"token":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","expires_at":"2026-01-02T00:00:00Z","user":{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","name":"Alice","email":"alice@example.com","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", body);
    let response = gateway(base_url, "unused")
        .login(LoginRequest {
            email: "alice@example.com".to_owned(),
            password: "secret-password".to_owned(),
        })
        .expect("login succeeds");
    assert_eq!(response.user.email, "alice@example.com");
    assert_eq!(response.token.len(), 64);
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("POST /api/v1/auth/login HTTP/1.1"));
    assert!(request.contains(r#""email":"alice@example.com""#));
    assert!(!request.to_ascii_lowercase().contains("authorization:"));
}

#[test]
fn falls_back_to_http_error_when_body_is_not_json() {
    let (base_url, handle) = serve_once("500 Internal Server Error", "text/plain", "boom");

    let error = gateway(base_url, "secret-token")
        .list_market_quotes(1, 10)
        .expect_err("500 should fail");
    assert!(matches!(
        error,
        GatewayError::Api { ref code, ref message }
            if code == "HTTP_ERROR" && message == "boom"
    ));
    handle.join().expect("mock server finished");
}
#[test]
fn strategy_and_template_delete_use_expected_paths() {
    let id = Uuid::nil();

    let (base_url, handle) = serve_once("204 No Content", "application/json", "");
    gateway(base_url, "secret-token")
        .delete_strategy(id)
        .expect("delete strategy succeeds");
    let request = handle.join().expect("mock server finished");
    assert!(
        request
            .starts_with("DELETE /api/v1/strategies/00000000-0000-0000-0000-000000000000 HTTP/1.1")
    );

    let (base_url, handle) = serve_once("204 No Content", "application/json", "");
    gateway(base_url, "secret-token")
        .delete_strategy_template(id)
        .expect("delete strategy template succeeds");
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with(
        "DELETE /api/v1/strategy-templates/00000000-0000-0000-0000-000000000000 HTTP/1.1"
    ));
}
#[test]
fn current_user_requests_auth_me() {
    let body = r#"{"id":"018f2f9e-4f8a-7b1c-9d2e-3a4b5c6d7e8f","name":"Alice","email":"alice@example.com","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", body);
    let user = gateway(base_url, "session-token")
        .current_user()
        .expect("current user succeeds");
    assert_eq!(user.email, "alice@example.com");
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("GET /api/v1/auth/me HTTP/1.1"));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer session-token")
    );
}

#[test]
fn backtest_history_uses_expected_paths_and_query() {
    let history_body = r#"{"items":[],"page":2,"page_size":5,"total":0}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", history_body);
    let page = gateway(base_url, "secret-token")
        .list_backtests(2, 5)
        .expect("list backtests succeeds");
    assert_eq!(page.page, 2);
    assert_eq!(page.page_size, 5);
    let request = handle.join().expect("mock server finished");
    assert!(request.starts_with("GET /api/v1/backtests?page=2&page_size=5 HTTP/1.1"));

    let id = Uuid::nil();
    let detail_body = r#"{"id":"00000000-0000-0000-0000-000000000000","strategy_id":"00000000-0000-0000-0000-000000000001","strategy_name":"Grid","strategy_type":"GRID","symbol":"BTC-USDT","interval":"1h","start_time":"2026-01-01T00:00:00Z","end_time":"2026-01-02T00:00:00Z","created_at":"2026-01-02T01:00:00Z","metrics":{"final_equity":"10000","total_return_pct":"0","max_drawdown_pct":"0","win_rate_pct":"0","trade_count":0},"trades":[],"equity":[]}"#;
    let (base_url, handle) = serve_once("200 OK", "application/json", detail_body);
    let detail = gateway(base_url, "secret-token")
        .get_backtest(id)
        .expect("get backtest succeeds");
    assert_eq!(detail.id, id);
    let request = handle.join().expect("mock server finished");
    assert!(
        request.starts_with("GET /api/v1/backtests/00000000-0000-0000-0000-000000000000 HTTP/1.1")
    );
}
