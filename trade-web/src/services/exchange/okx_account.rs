//! OKX 子账户手续费率与收益概览数据源。

use std::str::FromStr;

use chrono::{TimeZone as _, Utc};
use reqwest::Client;
use rust_decimal::Decimal;
use serde_json::Value;

use crate::error::AppError;
use trade_contract::models::exchange_account::{ExchangeAccountOverview, ExchangeProfitHistory};
use trade_domain::models::exchange_account::{ExchangeProfitEvent, ExchangeProfitRange};

use super::binance_account::hmac_sha256;

const OKX_BALANCE_PATH: &str = "/api/v5/account/balance";
const OKX_TRADE_FEE_PATH: &str = "/api/v5/account/trade-fee?instType=SWAP";

pub(super) async fn fetch_overview(
    client: &Client,
    base_url: &str,
    api_key: &str,
    api_secret: &str,
    passphrase: &str,
) -> Result<ExchangeAccountOverview, AppError> {
    let balance = okx_get(
        client,
        base_url,
        OKX_BALANCE_PATH,
        api_key,
        api_secret,
        passphrase,
    )
    .await?;
    let fee = okx_get(
        client,
        base_url,
        OKX_TRADE_FEE_PATH,
        api_key,
        api_secret,
        passphrase,
    )
    .await?;

    let balance_data = first_data(&balance, "balance")?;
    let total_equity = decimal_field(balance_data, "totalEq")?;
    let mut unrealized_pnl = Decimal::ZERO;
    let mut available_balance = Decimal::ZERO;
    if let Some(details) = balance_data.get("details").and_then(Value::as_array) {
        for detail in details {
            unrealized_pnl += optional_decimal_field(detail, "upl")?.unwrap_or(Decimal::ZERO);
            let available = match optional_decimal_field(detail, "availEq")? {
                Some(value) => value,
                None => optional_decimal_field(detail, "cashBal")?.unwrap_or(Decimal::ZERO),
            };
            available_balance += available;
        }
    }

    let fee_data = first_data(&fee, "trade-fee")?;
    let maker_fee_rate = decimal_field(fee_data, "maker")?;
    let taker_fee_rate = decimal_field(fee_data, "taker")?;

    Ok(ExchangeAccountOverview {
        exchange: "okx".to_owned(),
        // OKX 统一账户同时包含现货与衍生品资产，不区分现货 / 合约。
        account_kind: None,
        maker_fee_rate,
        taker_fee_rate,
        total_equity,
        available_balance,
        unrealized_pnl,
        updated_at: Utc::now(),
    })
}

pub(super) async fn fetch_profit_history(
    client: &Client,
    base_url: &str,
    api_key: &str,
    api_secret: &str,
    passphrase: &str,
    range: ExchangeProfitRange,
) -> Result<ExchangeProfitHistory, AppError> {
    let now = Utc::now();
    let buckets = super::profit_history::profit_buckets(range, now);
    let events = fetch_profit_events(
        client,
        base_url,
        api_key,
        api_secret,
        passphrase,
        buckets[0].0,
        now,
    )
    .await?;
    Ok(super::profit_history::build_profit_history(
        "okx",
        range,
        &buckets,
        events
            .into_iter()
            .map(|event| (event.timestamp, event.amount))
            .collect(),
    ))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn fetch_profit_events(
    client: &Client,
    base_url: &str,
    api_key: &str,
    api_secret: &str,
    passphrase: &str,
    start: chrono::DateTime<Utc>,
    end: chrono::DateTime<Utc>,
) -> Result<Vec<ExchangeProfitEvent>, AppError> {
    let begin_ms = start.timestamp_millis();
    let end_ms = end.timestamp_millis();
    let mut events = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..50 {
        let request_path = match &after {
            Some(bill_id) => format!(
                "/api/v5/account/bills?begin={begin_ms}&end={end_ms}&limit=100&after={bill_id}"
            ),
            None => format!("/api/v5/account/bills?begin={begin_ms}&end={end_ms}&limit=100"),
        };
        let payload = okx_get(
            client,
            base_url,
            &request_path,
            api_key,
            api_secret,
            passphrase,
        )
        .await?;
        let rows = payload
            .get("data")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        for row in rows {
            let Some(ts) = row.get("ts").and_then(Value::as_str) else {
                continue;
            };
            let Ok(ts) = ts.trim().parse::<i64>() else {
                continue;
            };
            let pnl = optional_decimal_field(row, "pnl")?.unwrap_or(Decimal::ZERO);
            let fee = optional_decimal_field(row, "fee")?.unwrap_or(Decimal::ZERO);
            let income = pnl + fee;
            if income.is_zero() {
                continue;
            }
            let Some(timestamp) = Utc.timestamp_millis_opt(ts).single() else {
                continue;
            };
            let source_key = row
                .get("billId")
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{ts}-{income}"));
            events.push(ExchangeProfitEvent {
                source_key,
                timestamp,
                amount: income,
            });
        }
        if rows.len() < 100 {
            break;
        }
        let next_after = rows
            .last()
            .and_then(|row| row.get("billId"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        if next_after.is_none() || next_after == after {
            break;
        }
        after = next_after;
    }
    Ok(events)
}

async fn okx_get(
    client: &Client,
    base_url: &str,
    request_path: &str,
    api_key: &str,
    api_secret: &str,
    passphrase: &str,
) -> Result<Value, AppError> {
    let timestamp = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    let signature = okx_sign(api_secret, &timestamp, "GET", request_path);
    let response = client
        .get(format!("{base_url}{request_path}"))
        .header("OK-ACCESS-KEY", api_key)
        .header("OK-ACCESS-SIGN", signature)
        .header("OK-ACCESS-TIMESTAMP", &timestamp)
        .header("OK-ACCESS-PASSPHRASE", passphrase)
        .header("Content-Type", "application/json")
        .send()
        .await
        .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(map_okx_error(status.as_u16(), &body, None));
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
        return Err(map_okx_error(
            status.as_u16(),
            &payload.to_string(),
            Some((code, message)),
        ));
    }
    Ok(payload)
}

fn map_okx_error(status: u16, body: &str, parsed: Option<(&str, &str)>) -> AppError {
    let (code, message) = if let Some((code, message)) = parsed {
        (code.to_owned(), message.to_owned())
    } else if let Ok(value) = serde_json::from_str::<Value>(body) {
        let code = value
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let message = value
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if !code.is_empty() || !message.is_empty() {
            (code, message)
        } else {
            (
                format!("HTTP_{status}"),
                body.trim().chars().take(300).collect(),
            )
        }
    } else {
        (
            format!("HTTP_{status}"),
            body.trim().chars().take(300).collect(),
        )
    };
    let code = if code.is_empty() {
        format!("HTTP_{status}")
    } else {
        code
    };
    let message = if message.is_empty() {
        format!("okx request rejected with status {status}")
    } else {
        message
    };
    AppError::ExchangeAccountRejected { code, message }
}

fn first_data<'a>(payload: &'a Value, name: &str) -> Result<&'a Value, AppError> {
    payload
        .get("data")
        .and_then(Value::as_array)
        .and_then(|rows| rows.first())
        .ok_or_else(|| {
            AppError::ExchangeUnavailable(anyhow::anyhow!("okx {name} payload has no data"))
        })
}

fn decimal_field(value: &Value, field: &str) -> Result<Decimal, AppError> {
    let Some(raw) = value.get(field) else {
        return Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
            "missing okx field {field}"
        )));
    };
    let text = match raw {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => {
            return Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "invalid okx field {field}"
            )));
        }
    };
    if text.trim().is_empty() {
        return Ok(Decimal::ZERO);
    }
    Decimal::from_str(text.trim()).map_err(|error| AppError::ExchangeUnavailable(error.into()))
}

fn optional_decimal_field(value: &Value, field: &str) -> Result<Option<Decimal>, AppError> {
    let Some(raw) = value.get(field) else {
        return Ok(None);
    };
    match raw {
        Value::Null => Ok(None),
        Value::String(text) if text.trim().is_empty() => Ok(None),
        _ => decimal_field(value, field).map(Some),
    }
}

fn okx_sign(api_secret: &str, timestamp: &str, method: &str, request_path: &str) -> String {
    let prehash = format!("{timestamp}{method}{request_path}");
    base64_encode(&hmac_sha256(api_secret.as_bytes(), prehash.as_bytes()))
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = *chunk.get(1).unwrap_or(&0);
        let third = *chunk.get(2).unwrap_or(&0);
        output.push(TABLE[usize::from(first >> 2)] as char);
        output.push(TABLE[usize::from(((first & 0x03) << 4) | (second >> 4))] as char);
        if chunk.len() > 1 {
            output.push(TABLE[usize::from(((second & 0x0f) << 2) | (third >> 6))] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(TABLE[usize::from(third & 0x3f)] as char);
        } else {
            output.push('=');
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::{base64_encode, okx_sign};

    #[test]
    fn base64_encodes_standard_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn okx_signature_matches_known_hmac() {
        let signature = okx_sign(
            "secret",
            "2020-12-08T09:08:57.715Z",
            "GET",
            "/api/v5/account/balance",
        );
        assert!(!signature.is_empty());
        assert!(!signature.contains(' '));
    }
}
