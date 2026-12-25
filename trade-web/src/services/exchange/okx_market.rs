//! OKX 公开现货行情接口数据源（含美股代币）。

use std::str::FromStr;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use serde_json::Value;

use crate::error::AppError;
use trade_contract::models::market::{ExchangeOrderBook, ExchangeOrderBookLevel, ExchangeTicker};
use trade_domain::models::market::{ExchangeKline, ExchangeMarket, KlineInterval};

use super::{ExchangeMarketSource, OKX_EXCHANGE, proxy::ExchangeHttpClient};

const OKX_TICKER_PATH: &str = "/api/v5/market/ticker";
const OKX_CANDLES_PATH: &str = "/api/v5/market/candles";
const OKX_BOOKS_PATH: &str = "/api/v5/market/books";

pub(super) struct OkxMarketSource {
    base_url: String,
    client: ExchangeHttpClient,
}

impl OkxMarketSource {
    pub(super) fn new(base_url: String, client: ExchangeHttpClient) -> Self {
        Self { base_url, client }
    }

    async fn get_data(&self, path: &str, query: &[(&str, String)]) -> Result<Value, AppError> {
        let response = self
            .client
            .client()
            .get(format!("{}{path}", self.base_url))
            .query(query)
            .send()
            .await
            .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "okx request {path} returned status {status}"
            )));
        }
        let payload = response
            .json::<Value>()
            .await
            .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
        let code = payload
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if code != "0" {
            let message = payload
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or_default();
            return Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "okx request failed: code={code}, msg={message}"
            )));
        }
        Ok(payload)
    }
}

fn okx_inst_id(symbol: &str) -> String {
    // OKX 美股代币现货使用 X 前缀，例如 SOXL/USDT -> XSOXL-USDT。
    if symbol == "SOXL-USDT" {
        "XSOXL-USDT".to_owned()
    } else {
        symbol.to_owned()
    }
}

/// 映射领域周期到 OKX K 线 `bar` 参数。
fn okx_bar(interval: KlineInterval) -> &'static str {
    match interval {
        KlineInterval::OneMinute => "1m",
        KlineInterval::FiveMinutes => "5m",
        KlineInterval::FifteenMinutes => "15m",
        KlineInterval::OneHour => "1H",
        KlineInterval::FourHours => "4H",
        KlineInterval::OneDay => "1D",
    }
}

impl ExchangeMarketSource for OkxMarketSource {
    fn ticker(
        &self,
        _exchange: ExchangeMarket,
        symbol: String,
    ) -> BoxFuture<'_, Result<ExchangeTicker, AppError>> {
        let inst_id = okx_inst_id(&symbol);
        Box::pin(async move {
            let payload = self
                .get_data(OKX_TICKER_PATH, &[("instId", inst_id)])
                .await?;
            let row = payload
                .get("data")
                .and_then(Value::as_array)
                .and_then(|rows| rows.first())
                .ok_or_else(|| {
                    AppError::ExchangeUnavailable(anyhow::anyhow!("okx ticker empty"))
                })?;
            let last = parse_decimal(row, "last")?;
            let open = parse_decimal(row, "open24h")?;
            let change_percent = if open.is_zero() {
                Decimal::ZERO
            } else {
                ((last - open) / open * Decimal::from(100)).round_dp(4)
            };
            Ok(ExchangeTicker {
                exchange: OKX_EXCHANGE.to_owned(),
                symbol,
                price: last.round_dp(4),
                change_percent,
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
        let inst_id = okx_inst_id(&symbol);
        Box::pin(async move {
            let bar = okx_bar(interval);
            let payload = self
                .get_data(
                    OKX_CANDLES_PATH,
                    &[
                        ("instId", inst_id),
                        ("bar", bar.to_owned()),
                        ("limit", limit.min(300).to_string()),
                    ],
                )
                .await?;
            let rows = payload
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    AppError::ExchangeUnavailable(anyhow::anyhow!("okx klines data missing"))
                })?;
            let mut items = Vec::with_capacity(rows.len());
            for row in rows.iter().rev() {
                let fields = row.as_array().ok_or_else(|| {
                    AppError::ExchangeUnavailable(anyhow::anyhow!("okx kline row invalid"))
                })?;
                let ts = fields
                    .first()
                    .and_then(Value::as_str)
                    .and_then(|text| text.parse::<i64>().ok())
                    .ok_or_else(|| {
                        AppError::ExchangeUnavailable(anyhow::anyhow!("okx kline ts invalid"))
                    })?;
                let open_time = DateTime::from_timestamp_millis(ts).ok_or_else(|| {
                    AppError::ExchangeUnavailable(anyhow::anyhow!("okx kline time invalid"))
                })?;
                let text = |index: usize| -> Result<&str, AppError> {
                    fields.get(index).and_then(Value::as_str).ok_or_else(|| {
                        AppError::ExchangeUnavailable(anyhow::anyhow!(
                            "okx kline field {index} missing"
                        ))
                    })
                };
                items.push(ExchangeKline {
                    open_time,
                    open: parse_text(text(1)?, 4)?,
                    high: parse_text(text(2)?, 4)?,
                    low: parse_text(text(3)?, 4)?,
                    close: parse_text(text(4)?, 4)?,
                    volume: parse_text(text(5)?, 8)?,
                });
            }
            Ok(items)
        })
    }

    fn depth(
        &self,
        _exchange: ExchangeMarket,
        symbol: String,
        limit: u32,
    ) -> BoxFuture<'_, Result<ExchangeOrderBook, AppError>> {
        let inst_id = okx_inst_id(&symbol);
        Box::pin(async move {
            let payload = self
                .get_data(
                    OKX_BOOKS_PATH,
                    &[("instId", inst_id), ("sz", limit.to_string())],
                )
                .await?;
            let book = payload
                .get("data")
                .and_then(Value::as_array)
                .and_then(|rows| rows.first())
                .ok_or_else(|| {
                    AppError::ExchangeUnavailable(anyhow::anyhow!("okx depth data missing"))
                })?;
            let bids = parse_levels(book.get("bids"))?;
            let mut asks = parse_levels(book.get("asks"))?;
            asks.sort_by_key(|level| level.price);
            let mut bids = bids;
            bids.sort_by_key(|level| std::cmp::Reverse(level.price));
            let ts = book
                .get("ts")
                .and_then(Value::as_str)
                .and_then(|text| text.parse::<i64>().ok())
                .unwrap_or_default();
            Ok(ExchangeOrderBook {
                exchange: OKX_EXCHANGE.to_owned(),
                symbol,
                last_update_id: ts,
                bids,
                asks,
                updated_at: Utc::now(),
            })
        })
    }
}

fn parse_levels(value: Option<&Value>) -> Result<Vec<ExchangeOrderBookLevel>, AppError> {
    let rows = value.and_then(Value::as_array).ok_or_else(|| {
        AppError::ExchangeUnavailable(anyhow::anyhow!("okx depth levels missing"))
    })?;
    rows.iter()
        .map(|row| {
            let fields = row.as_array().ok_or_else(|| {
                AppError::ExchangeUnavailable(anyhow::anyhow!("okx depth level invalid"))
            })?;
            let price = fields.first().and_then(Value::as_str).ok_or_else(|| {
                AppError::ExchangeUnavailable(anyhow::anyhow!("okx depth price missing"))
            })?;
            let quantity = fields.get(1).and_then(Value::as_str).ok_or_else(|| {
                AppError::ExchangeUnavailable(anyhow::anyhow!("okx depth qty missing"))
            })?;
            Ok(ExchangeOrderBookLevel {
                price: parse_text(price, 4)?,
                quantity: parse_text(quantity, 8)?,
            })
        })
        .collect()
}

fn parse_decimal(value: &Value, field: &str) -> Result<Decimal, AppError> {
    let text = value.get(field).and_then(Value::as_str).ok_or_else(|| {
        AppError::ExchangeUnavailable(anyhow::anyhow!("okx field {field} missing"))
    })?;
    parse_text(text, 8)
}

fn parse_text(raw: &str, scale: u32) -> Result<Decimal, AppError> {
    Decimal::from_str(raw.trim())
        .map(|value| value.round_dp(scale))
        .map_err(|error| AppError::ExchangeUnavailable(error.into()))
}

#[cfg(test)]
mod tests {
    use trade_domain::models::market::KlineInterval;

    use super::okx_bar;

    #[test]
    fn maps_all_kline_intervals_to_okx_bar_codes() {
        assert_eq!(okx_bar(KlineInterval::OneMinute), "1m");
        assert_eq!(okx_bar(KlineInterval::FiveMinutes), "5m");
        assert_eq!(okx_bar(KlineInterval::FifteenMinutes), "15m");
        assert_eq!(okx_bar(KlineInterval::OneHour), "1H");
        assert_eq!(okx_bar(KlineInterval::FourHours), "4H");
        assert_eq!(okx_bar(KlineInterval::OneDay), "1D");
    }
}
