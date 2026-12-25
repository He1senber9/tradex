//! 币安公开行情接口数据源与响应解析。

use std::str::FromStr;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;

use crate::error::AppError;
use trade_contract::models::market::{ExchangeOrderBook, ExchangeOrderBookLevel, ExchangeTicker};
use trade_domain::models::market::{ExchangeKline, ExchangeMarket, KlineInterval};

use super::{BINANCE_EXCHANGE, ExchangeMarketSource, proxy::ExchangeHttpClient};

/// 币安现货 K 线接口路径。
const BINANCE_KLINES_PATH: &str = "/api/v3/klines";
/// 币安现货盘口接口路径。
const BINANCE_DEPTH_PATH: &str = "/api/v3/depth";
/// 对外暴露的金额与涨跌幅最多保留 4 位小数，与 [`trade_domain::models::market::MarketQuote`]
/// 保持一致。
const AMOUNT_SCALE: u32 = 4;
/// K 线成交量最多保留 8 位小数，覆盖小数位较多的交易对。
const VOLUME_SCALE: u32 = 8;

#[derive(Clone, Copy)]
pub(super) enum BinanceMarketKind {
    Spot,
    Futures,
}

/// 币安公开行情接口的最小实现。
pub(super) struct BinanceMarketSource {
    base_url: String,
    client: ExchangeHttpClient,
    kind: BinanceMarketKind,
}

impl BinanceMarketSource {
    pub(super) fn new(base_url: String, client: ExchangeHttpClient) -> Self {
        Self {
            base_url,
            client,
            kind: BinanceMarketKind::Spot,
        }
    }

    pub(super) fn futures(base_url: String, client: ExchangeHttpClient) -> Self {
        Self {
            base_url,
            client,
            kind: BinanceMarketKind::Futures,
        }
    }

    fn ticker_path(&self) -> &'static str {
        match self.kind {
            BinanceMarketKind::Spot => "/api/v3/ticker/24hr",
            BinanceMarketKind::Futures => "/fapi/v1/ticker/24hr",
        }
    }

    fn klines_path(&self) -> &'static str {
        match self.kind {
            BinanceMarketKind::Spot => BINANCE_KLINES_PATH,
            BinanceMarketKind::Futures => "/fapi/v1/klines",
        }
    }

    fn depth_path(&self) -> &'static str {
        match self.kind {
            BinanceMarketKind::Spot => BINANCE_DEPTH_PATH,
            BinanceMarketKind::Futures => "/fapi/v1/depth",
        }
    }
}

/// 币安 24 小时行情响应中本服务使用的字段。
#[derive(Debug, Deserialize)]
struct BinanceTickerPayload {
    #[serde(rename = "lastPrice")]
    last_price: String,
    #[serde(rename = "priceChangePercent")]
    price_change_percent: String,
}

/// 币安盘口响应。
#[derive(Debug, Deserialize)]
struct BinanceDepthPayload {
    #[serde(rename = "lastUpdateId")]
    last_update_id: i64,
    bids: Vec<(String, String)>,
    asks: Vec<(String, String)>,
}

impl ExchangeMarketSource for BinanceMarketSource {
    fn ticker(
        &self,
        _exchange: ExchangeMarket,
        symbol: String,
    ) -> BoxFuture<'_, Result<ExchangeTicker, AppError>> {
        let url = format!("{}{}", self.base_url, self.ticker_path());
        // 币安交易对不带分隔符，本服务的规范化代码是 `BTC-USDT` 形式。
        let pair = symbol.replace('-', "");
        Box::pin(async move {
            let payload = self.get_json(&url, &[("symbol", pair)]).await?;
            let payload =
                serde_json::from_value::<BinanceTickerPayload>(payload).map_err(exchange_error)?;

            Ok(ExchangeTicker {
                exchange: BINANCE_EXCHANGE.to_owned(),
                symbol,
                price: parse_amount(&payload.last_price)?,
                change_percent: parse_amount(&payload.price_change_percent)?,
                updated_at: Utc::now(),
            })
        })
    }

    fn klines(
        &self,
        _exchange: ExchangeMarket,
        symbol: String,
        interval: KlineInterval,
        limit: u32,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, AppError>> {
        let url = format!("{}{}", self.base_url, self.klines_path());
        let pair = symbol.replace('-', "");
        Box::pin(async move {
            let payload = self
                .get_json(
                    &url,
                    &[
                        ("symbol", pair),
                        ("interval", interval.as_str().to_owned()),
                        ("limit", limit.to_string()),
                    ],
                )
                .await?;
            let rows = payload.as_array().ok_or_else(|| {
                exchange_error(anyhow::anyhow!("binance klines payload is not an array"))
            })?;
            rows.iter()
                .map(|row| {
                    let fields = row.as_array().ok_or_else(|| {
                        exchange_error(anyhow::anyhow!("binance kline row is not an array"))
                    })?;
                    parse_kline_row(fields)
                })
                .collect()
        })
    }

    fn depth(
        &self,
        _exchange: ExchangeMarket,
        symbol: String,
        limit: u32,
    ) -> BoxFuture<'_, Result<ExchangeOrderBook, AppError>> {
        let url = format!("{}{}", self.base_url, self.depth_path());
        let pair = symbol.replace('-', "");
        Box::pin(async move {
            let payload = self
                .get_json(&url, &[("symbol", pair), ("limit", limit.to_string())])
                .await?;
            let payload =
                serde_json::from_value::<BinanceDepthPayload>(payload).map_err(exchange_error)?;
            Ok(ExchangeOrderBook {
                exchange: BINANCE_EXCHANGE.to_owned(),
                symbol,
                last_update_id: payload.last_update_id,
                bids: parse_depth_levels(&payload.bids)?,
                asks: parse_depth_levels(&payload.asks)?,
                updated_at: Utc::now(),
            })
        })
    }

    fn historical_klines(
        &self,
        symbol: String,
        interval: KlineInterval,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeKline>, AppError>> {
        let url = format!("{}{}", self.base_url, self.klines_path());
        let pair = symbol.replace('-', "");
        Box::pin(async move {
            let end_ms = end.timestamp_millis();
            let mut cursor = start.timestamp_millis();
            let mut all = Vec::new();
            for _ in 0..200 {
                if cursor > end_ms {
                    break;
                }
                let payload = self
                    .get_json(
                        &url,
                        &[
                            ("symbol", pair.clone()),
                            ("interval", interval.as_str().to_owned()),
                            ("limit", "1000".to_owned()),
                            ("startTime", cursor.to_string()),
                            ("endTime", end_ms.to_string()),
                        ],
                    )
                    .await?;
                let rows = payload.as_array().ok_or_else(|| {
                    exchange_error(anyhow::anyhow!("binance klines payload is not an array"))
                })?;
                if rows.is_empty() {
                    break;
                }
                let mut last_open_ms = cursor;
                for row in rows {
                    let fields = row.as_array().ok_or_else(|| {
                        exchange_error(anyhow::anyhow!("binance kline row is not an array"))
                    })?;
                    let kline = parse_kline_row(fields)?;
                    last_open_ms = kline.open_time.timestamp_millis();
                    all.push(kline);
                }
                if rows.len() < 1000 {
                    break;
                }
                cursor = last_open_ms + 1;
            }
            Ok(all)
        })
    }
}

impl BinanceMarketSource {
    /// 发送 GET 请求并解析 JSON 响应，统一处理超时与非成功状态。
    async fn get_json(&self, url: &str, query: &[(&str, String)]) -> Result<Value, AppError> {
        let response = self
            .client
            .client()
            .get(url)
            .query(query)
            .send()
            .await
            .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "binance request {url} returned status {status}"
            )));
        }
        response
            .json::<Value>()
            .await
            .map_err(|error| AppError::ExchangeUnavailable(error.into()))
    }
}

fn parse_depth_levels(rows: &[(String, String)]) -> Result<Vec<ExchangeOrderBookLevel>, AppError> {
    rows.iter()
        .map(|(price, quantity)| {
            Ok(ExchangeOrderBookLevel {
                price: parse_amount(price)?,
                quantity: parse_scaled(quantity, VOLUME_SCALE)?,
            })
        })
        .collect()
}

/// 解析币安 K 线数组中的一行。
///
/// 币安按 `[开盘时间, 开, 高, 低, 收, 成交量, ...]` 返回每根 K 线，其余字段
/// 本服务暂不使用。
fn parse_kline_row(fields: &[Value]) -> Result<ExchangeKline, AppError> {
    let open_time_ms = fields
        .first()
        .and_then(Value::as_i64)
        .ok_or_else(|| exchange_error(anyhow::anyhow!("binance kline missing open time")))?;
    let open_time = DateTime::from_timestamp_millis(open_time_ms)
        .ok_or_else(|| exchange_error(anyhow::anyhow!("binance kline open time out of range")))?;
    let text = |index: usize| -> Result<&str, AppError> {
        fields.get(index).and_then(Value::as_str).ok_or_else(|| {
            exchange_error(anyhow::anyhow!(
                "binance kline missing field at index {index}"
            ))
        })
    };

    Ok(ExchangeKline {
        open_time,
        open: parse_amount(text(1)?)?,
        high: parse_amount(text(2)?)?,
        low: parse_amount(text(3)?)?,
        close: parse_amount(text(4)?)?,
        volume: parse_scaled(text(5)?, VOLUME_SCALE)?,
    })
}

fn exchange_error(error: impl Into<anyhow::Error>) -> AppError {
    AppError::ExchangeUnavailable(error.into())
}

/// 解析交易所返回的十进制字符串并截断到对外契约允许的精度。
///
/// 币安返回 8 位小数（如 `44310.99000000`），超出本地报价表 4 位小数的约定，
/// 因此统一四舍五入，避免把上游精度细节泄露给客户端。
fn parse_amount(raw: &str) -> Result<Decimal, AppError> {
    parse_scaled(raw, AMOUNT_SCALE)
}

fn parse_scaled(raw: &str, scale: u32) -> Result<Decimal, AppError> {
    let value = Decimal::from_str(raw.trim()).map_err(exchange_error)?;
    Ok(value.round_dp(scale))
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use serde_json::json;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use trade_domain::models::market::{ExchangeMarket, KlineInterval};

    use super::{
        BinanceMarketKind, BinanceMarketSource, parse_amount, parse_kline_row, parse_scaled,
    };
    use crate::services::exchange::{
        ExchangeMarketSource,
        proxy::{DEFAULT_EXCHANGE_PROXY_URL, ExchangeHttpClient, ExchangeProxyState},
    };

    async fn captured_klines_request(kind: BinanceMarketKind, interval: KlineInterval) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local test server");
        let address = listener.local_addr().expect("local address");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept request");
            let mut request = Vec::new();
            let mut buffer = [0_u8; 1024];
            loop {
                let read = socket.read(&mut buffer).await.expect("read request");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let body = r#"[[1766044800000,"44310.99","44400","44200.5","44350.25","123.456789",1766044859999,"0",10,"0","0","0"]]"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket
                .write_all(response.as_bytes())
                .await
                .expect("write response");
            String::from_utf8(request).expect("request is utf-8")
        });
        let proxy = Arc::new(ExchangeProxyState::new(
            false,
            DEFAULT_EXCHANGE_PROXY_URL.to_owned(),
        ));
        let client = ExchangeHttpClient::new(Duration::from_secs(5), proxy)
            .expect("build exchange http client");
        let base_url = format!("http://{address}");
        let source = match kind {
            BinanceMarketKind::Spot => BinanceMarketSource::new(base_url, client),
            BinanceMarketKind::Futures => BinanceMarketSource::futures(base_url, client),
        };
        let klines = source
            .klines(ExchangeMarket::Binance, "BTC-USDT".to_owned(), interval, 60)
            .await
            .expect("klines request succeeds");
        assert_eq!(klines.len(), 1);
        server.await.expect("server task completes")
    }

    #[tokio::test]
    async fn binance_klines_requests_forward_all_intervals_for_spot_and_futures() {
        let cases = [
            (KlineInterval::OneMinute, "1m"),
            (KlineInterval::FiveMinutes, "5m"),
            (KlineInterval::FifteenMinutes, "15m"),
            (KlineInterval::OneHour, "1h"),
            (KlineInterval::FourHours, "4h"),
            (KlineInterval::OneDay, "1d"),
        ];
        for (kind, path) in [
            (BinanceMarketKind::Spot, "/api/v3/klines"),
            (BinanceMarketKind::Futures, "/fapi/v1/klines"),
        ] {
            for (interval, raw) in cases {
                let request = captured_klines_request(kind, interval).await;
                let request_line = request.lines().next().expect("request line");
                assert!(
                    request_line.starts_with(&format!("GET {path}?")),
                    "unexpected request line: {request_line}"
                );
                assert!(
                    request_line.contains(&format!("interval={raw}")),
                    "missing interval {raw} in request line: {request_line}"
                );
                assert!(request_line.contains("symbol=BTCUSDT"));
                assert!(request_line.contains("limit=60"));
            }
        }
    }

    #[test]
    fn parses_and_rounds_exchange_amounts() {
        assert_eq!(
            parse_amount("44310.99000000").unwrap(),
            parse_amount("44310.99").unwrap()
        );
        assert_eq!(parse_amount("-2.752").unwrap().to_string(), "-2.752");
        assert_eq!(
            parse_scaled("1234.123456789", 8).unwrap().to_string(),
            "1234.12345679"
        );
    }

    #[test]
    fn rejects_unparsable_amounts() {
        assert!(parse_amount("not-a-number").is_err());
    }

    #[test]
    fn parses_binance_kline_row() {
        let row = json!([
            1766044800000_i64,
            "44310.99000000",
            "44400.00000000",
            "44200.50000000",
            "44350.25000000",
            "123.45678900",
            1766044859999_i64,
            "0",
            10,
            "0",
            "0",
            "0"
        ]);
        let fields = row.as_array().expect("kline row is an array");
        let kline = parse_kline_row(fields).expect("kline row parses");

        assert_eq!(kline.open, parse_amount("44310.99").unwrap());
        assert_eq!(kline.high, parse_amount("44400").unwrap());
        assert_eq!(kline.low, parse_amount("44200.5").unwrap());
        assert_eq!(kline.close, parse_amount("44350.25").unwrap());
        assert_eq!(kline.volume, parse_scaled("123.456789", 8).unwrap());
        assert_eq!(kline.open_time.timestamp_millis(), 1766044800000);
    }

    #[test]
    fn rejects_malformed_kline_row() {
        let row = json!([1766044800000_i64, "44310.99"]);
        let fields = row.as_array().expect("kline row is an array");
        assert!(parse_kline_row(fields).is_err());
    }
}
