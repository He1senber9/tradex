//! 币安合约账户仓位数据源与签名实现。
//!
//! 使用 HMAC-SHA256 对查询串签名并调用币安 USDⓈ-M 合约 `positionRisk`
//! 接口。API Secret 只参与本地签名，不写入 URL、日志或错误信息。

use std::str::FromStr;

use chrono::{TimeZone as _, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{AppError, ValidationIssue};
use trade_contract::models::exchange_account::{
    ExchangeAccountOverview, ExchangeAccountOverviewRequest, ExchangeEgressIp,
    ExchangeProfitHistory, ExchangeProfitHistoryRequest,
};
use trade_domain::models::{
    binance::{BinancePosition, BinancePositionSide},
    exchange_account::{ExchangeAccountKind, ExchangeAccountProvider, ExchangeProfitEvent},
};

use super::{ExchangeAccountSource, proxy::ExchangeHttpClient};

/// 币安 USDⓈ-M 合约账户仓位接口路径。
const BINANCE_POSITION_RISK_PATH: &str = "/fapi/v2/positionRisk";
/// 币安 USDⓈ-M 合约账户资产接口路径。
const BINANCE_FUTURES_ACCOUNT_PATH: &str = "/fapi/v2/account";
/// 币安 USDⓈ-M 合约手续费率接口路径。
const BINANCE_FUTURES_COMMISSION_RATE_PATH: &str = "/fapi/v1/commissionRate";
/// 币安 USDⓈ-M 合约收益流水接口路径。
const BINANCE_FUTURES_INCOME_PATH: &str = "/fapi/v1/income";
/// 币安现货账户资产接口路径。
const BINANCE_SPOT_ACCOUNT_PATH: &str = "/api/v3/account";
/// 币安现货最新价格接口路径，用于把各币种余额折算为 USDT。
const BINANCE_SPOT_TICKER_PRICE_PATH: &str = "/api/v3/ticker/price";
/// 币安无 USDT 交易对时按 1:1 折算的稳定币。
const SPOT_STABLE_ASSETS: &[&str] = &[
    "USDT", "USDC", "BUSD", "FDUSD", "TUSD", "DAI", "USDP", "USDD",
];
/// 签名请求接收窗口，减少本地与交易所时钟轻微偏差导致的拒绝。
const RECV_WINDOW_MS: u64 = 5_000;
/// 仓位数量、价格和名义价值保留的小数位数。
const POSITION_SCALE: u32 = 8;

/// 币安账户接口的最小实现。
pub(super) struct BinanceAccountSource {
    futures_base_url: String,
    spot_base_url: String,
    okx_base_url: String,
    client: ExchangeHttpClient,
}

impl BinanceAccountSource {
    pub(super) fn new(
        futures_base_url: String,
        spot_base_url: String,
        okx_base_url: String,
        client: ExchangeHttpClient,
    ) -> Self {
        Self {
            futures_base_url,
            spot_base_url,
            okx_base_url,
            client,
        }
    }

    async fn signed_get_value(
        &self,
        base_url: &str,
        path: &str,
        params: &str,
        api_key: &str,
        api_secret: &str,
    ) -> Result<Value, AppError> {
        let timestamp = Utc::now().timestamp_millis();
        let query = if params.is_empty() {
            format!("recvWindow={RECV_WINDOW_MS}&timestamp={timestamp}")
        } else {
            format!("{params}&recvWindow={RECV_WINDOW_MS}&timestamp={timestamp}")
        };
        let signature = sign_query(api_secret, &query);
        let url = format!("{base_url}{path}?{query}&signature={signature}");
        let response = self
            .client
            .client()
            .get(&url)
            .header("X-MBX-APIKEY", api_key)
            .send()
            .await
            .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(map_overview_error(status.as_u16(), &body));
        }
        response
            .json::<Value>()
            .await
            .map_err(|error| AppError::ExchangeUnavailable(error.into()))
    }
}

impl ExchangeAccountSource for BinanceAccountSource {
    fn binance_positions(
        &self,
        api_key: String,
        api_secret: String,
    ) -> BoxFuture<'_, Result<Vec<BinancePosition>, AppError>> {
        Box::pin(async move {
            let timestamp = Utc::now().timestamp_millis();
            let query = format!("recvWindow={RECV_WINDOW_MS}&timestamp={timestamp}");
            let signature = sign_query(&api_secret, &query);
            let url = format!(
                "{}{BINANCE_POSITION_RISK_PATH}?{query}&signature={signature}",
                self.futures_base_url
            );
            let response = self
                .client
                .client()
                .get(&url)
                .header("X-MBX-APIKEY", api_key)
                .send()
                .await
                .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
            let status = response.status();
            if !status.is_success() {
                let body = response.text().await.unwrap_or_default();
                return Err(map_account_error(status.as_u16(), &body));
            }
            let payload = response
                .json::<Value>()
                .await
                .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
            let rows = payload.as_array().ok_or_else(|| {
                AppError::ExchangeUnavailable(anyhow::anyhow!(
                    "binance position payload is not an array"
                ))
            })?;
            let now = Utc::now();
            let mut positions = Vec::new();
            for row in rows {
                if let Some(position) = parse_position_risk(row, now)? {
                    positions.push(position);
                }
            }
            positions.sort_by(|left, right| left.symbol.cmp(&right.symbol));
            Ok(positions)
        })
    }

    fn egress_ip(&self) -> BoxFuture<'_, Result<ExchangeEgressIp, AppError>> {
        Box::pin(async move {
            let mut last_error = None;
            let client = self.client.client();
            for url in ["https://api.ipify.org", "https://ifconfig.me/ip"] {
                match client.get(url).send().await {
                    Ok(response) if response.status().is_success() => match response.text().await {
                        Ok(text) => {
                            let ip = text.trim();
                            if !ip.is_empty() && ip.parse::<std::net::IpAddr>().is_ok() {
                                return Ok(ExchangeEgressIp { ip: ip.to_owned() });
                            }
                            last_error =
                                Some(anyhow::anyhow!("invalid egress ip response from {url}"));
                        }
                        Err(error) => last_error = Some(error.into()),
                    },
                    Ok(response) => {
                        last_error = Some(anyhow::anyhow!(
                            "egress ip request to {url} failed with status {}",
                            response.status()
                        ));
                    }
                    Err(error) => last_error = Some(error.into()),
                }
            }
            Err(AppError::ExchangeUnavailable(last_error.unwrap_or_else(
                || anyhow::anyhow!("unable to determine exchange egress ip"),
            )))
        })
    }

    fn profit_events(
        &self,
        exchange: ExchangeAccountProvider,
        account_kind: Option<ExchangeAccountKind>,
        api_key: String,
        api_secret: String,
        passphrase: String,
        start: chrono::DateTime<Utc>,
        end: chrono::DateTime<Utc>,
    ) -> BoxFuture<'_, Result<Vec<ExchangeProfitEvent>, AppError>> {
        Box::pin(async move {
            match exchange {
                ExchangeAccountProvider::Binance => {
                    let kind = self
                        .resolve_kind(account_kind, &api_key, &api_secret)
                        .await?;
                    if kind == ExchangeAccountKind::Spot {
                        // 现货成交不计入合约流水，收益历史后续接入现货接口后再补充。
                        return Ok(Vec::new());
                    }
                    let start_ms = start.timestamp_millis();
                    let end_ms = end.timestamp_millis();
                    let mut events = Vec::new();
                    for page in 1..=50 {
                        let params =
                            format!("startTime={start_ms}&endTime={end_ms}&limit=1000&page={page}");
                        let payload = self
                            .signed_get_value(
                                &self.futures_base_url,
                                "/fapi/v1/income",
                                &params,
                                &api_key,
                                &api_secret,
                            )
                            .await?;
                        let rows = payload.as_array().ok_or_else(|| {
                            AppError::ExchangeUnavailable(anyhow::anyhow!(
                                "binance income payload is not an array"
                            ))
                        })?;
                        for row in rows {
                            let income_type = row
                                .get("incomeType")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            let is_profit_type = matches!(
                                income_type,
                                "REALIZED_PNL"
                                    | "FUNDING_FEE"
                                    | "COMMISSION"
                                    | "COMMISSION_REBATE"
                                    | "INSURANCE_CLEAR"
                                    | "REFERRAL_KICKBACK"
                                    | "REFERRAL_REBATE"
                            );
                            if !is_profit_type {
                                continue;
                            }
                            let Some(income) = row.get("income").and_then(Value::as_str) else {
                                continue;
                            };
                            let Ok(income) = Decimal::from_str(income.trim()) else {
                                continue;
                            };
                            let Some(time) = row.get("time").and_then(Value::as_i64) else {
                                continue;
                            };
                            let Some(timestamp) = Utc.timestamp_millis_opt(time).single() else {
                                continue;
                            };
                            let source_key = row
                                .get("tranId")
                                .map(|value| match value {
                                    Value::String(text) => text.clone(),
                                    other => other.to_string(),
                                })
                                .filter(|text| !text.trim().is_empty())
                                .unwrap_or_else(|| {
                                    format!(
                                        "{time}-{income_type}-{income}-{}",
                                        row.get("symbol")
                                            .and_then(Value::as_str)
                                            .unwrap_or_default()
                                    )
                                });
                            events.push(ExchangeProfitEvent {
                                source_key,
                                timestamp,
                                amount: income,
                            });
                        }
                        if rows.len() < 1000 {
                            break;
                        }
                    }
                    Ok(events)
                }
                ExchangeAccountProvider::Okx => {
                    let client = self.client.client();
                    super::okx_account::fetch_profit_events(
                        &client,
                        &self.okx_base_url,
                        &api_key,
                        &api_secret,
                        &passphrase,
                        start,
                        end,
                    )
                    .await
                }
            }
        })
    }

    fn profit_history(
        &self,
        request: ExchangeProfitHistoryRequest,
    ) -> BoxFuture<'_, Result<ExchangeProfitHistory, AppError>> {
        Box::pin(async move {
            match request.exchange {
                ExchangeAccountProvider::Binance => {
                    let now = Utc::now();
                    let buckets = super::profit_history::profit_buckets(request.range, now);
                    let kind = self
                        .resolve_kind(request.account_kind, &request.api_key, &request.api_secret)
                        .await?;
                    if kind == ExchangeAccountKind::Spot {
                        // 现货成交不计入合约流水，先返回空收益曲线。
                        return Ok(super::profit_history::build_profit_history(
                            "binance",
                            request.range,
                            &buckets,
                            Vec::new(),
                        ));
                    }
                    let start_ms = buckets[0].0.timestamp_millis();
                    let end_ms = now.timestamp_millis();
                    let mut events = Vec::new();
                    for page in 1..=50 {
                        let params =
                            format!("startTime={start_ms}&endTime={end_ms}&limit=1000&page={page}");
                        let payload = self
                            .signed_get_value(
                                &self.futures_base_url,
                                BINANCE_FUTURES_INCOME_PATH,
                                &params,
                                &request.api_key,
                                &request.api_secret,
                            )
                            .await?;
                        let rows = payload.as_array().ok_or_else(|| {
                            AppError::ExchangeUnavailable(anyhow::anyhow!(
                                "binance income payload is not an array"
                            ))
                        })?;
                        for row in rows {
                            let income_type = row
                                .get("incomeType")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            let is_profit_type = matches!(
                                income_type,
                                "REALIZED_PNL"
                                    | "FUNDING_FEE"
                                    | "COMMISSION"
                                    | "COMMISSION_REBATE"
                                    | "INSURANCE_CLEAR"
                                    | "REFERRAL_KICKBACK"
                                    | "REFERRAL_REBATE"
                            );
                            if !is_profit_type {
                                continue;
                            }
                            let Some(income) = row.get("income").and_then(Value::as_str) else {
                                continue;
                            };
                            let Ok(income) = Decimal::from_str(income.trim()) else {
                                continue;
                            };
                            let Some(time) = row.get("time").and_then(Value::as_i64) else {
                                continue;
                            };
                            if let Some(timestamp) = Utc.timestamp_millis_opt(time).single() {
                                events.push((timestamp, income));
                            }
                        }
                        if rows.len() < 1000 {
                            break;
                        }
                    }
                    Ok(super::profit_history::build_profit_history(
                        "binance",
                        request.range,
                        &buckets,
                        events,
                    ))
                }
                ExchangeAccountProvider::Okx => {
                    let client = self.client.client();
                    super::okx_account::fetch_profit_history(
                        &client,
                        &self.okx_base_url,
                        &request.api_key,
                        &request.api_secret,
                        &request.passphrase,
                        request.range,
                    )
                    .await
                }
            }
        })
    }

    fn account_overview(
        &self,
        request: ExchangeAccountOverviewRequest,
    ) -> BoxFuture<'_, Result<ExchangeAccountOverview, AppError>> {
        Box::pin(async move {
            match request.exchange {
                ExchangeAccountProvider::Binance => {
                    self.binance_overview(
                        request.account_kind,
                        &request.api_key,
                        &request.api_secret,
                    )
                    .await
                }
                ExchangeAccountProvider::Okx => {
                    let client = self.client.client();
                    super::okx_account::fetch_overview(
                        &client,
                        &self.okx_base_url,
                        &request.api_key,
                        &request.api_secret,
                        &request.passphrase,
                    )
                    .await
                }
            }
        })
    }
}

impl BinanceAccountSource {
    /// 按请求的账户类型查询币安概览；未指定时自动探测。
    async fn binance_overview(
        &self,
        account_kind: Option<ExchangeAccountKind>,
        api_key: &str,
        api_secret: &str,
    ) -> Result<ExchangeAccountOverview, AppError> {
        match account_kind {
            Some(ExchangeAccountKind::Spot) => self.spot_overview(api_key, api_secret).await,
            Some(ExchangeAccountKind::Futures) => self.futures_overview(api_key, api_secret).await,
            None => match self.futures_overview(api_key, api_secret).await {
                Ok(overview) if !overview.total_equity.is_zero() => Ok(overview),
                Ok(_) => self.spot_overview(api_key, api_secret).await,
                Err(futures_error) => match self.spot_overview(api_key, api_secret).await {
                    Ok(overview) => Ok(overview),
                    Err(_) => Err(futures_error),
                },
            },
        }
    }

    /// 自动探测账户类型：合约有余额用合约，否则用现货。
    async fn resolve_kind(
        &self,
        account_kind: Option<ExchangeAccountKind>,
        api_key: &str,
        api_secret: &str,
    ) -> Result<ExchangeAccountKind, AppError> {
        if let Some(kind) = account_kind {
            return Ok(kind);
        }
        let overview = self.binance_overview(None, api_key, api_secret).await?;
        Ok(overview
            .account_kind
            .unwrap_or(ExchangeAccountKind::Futures))
    }

    /// 查询币安 USDⓈ-M 合约账户概览。
    async fn futures_overview(
        &self,
        api_key: &str,
        api_secret: &str,
    ) -> Result<ExchangeAccountOverview, AppError> {
        let account = self
            .signed_get_value(
                &self.futures_base_url,
                BINANCE_FUTURES_ACCOUNT_PATH,
                "",
                api_key,
                api_secret,
            )
            .await?;
        let fee = self
            .signed_get_value(
                &self.futures_base_url,
                BINANCE_FUTURES_COMMISSION_RATE_PATH,
                "symbol=BTCUSDT",
                api_key,
                api_secret,
            )
            .await?;
        let wallet = parse_overview_decimal(&account, "totalWalletBalance")?;
        let unrealized_pnl = parse_overview_decimal(&account, "totalUnrealizedProfit")?;
        let total_equity = optional_overview_decimal(&account, "totalMarginBalance")?
            .unwrap_or(wallet + unrealized_pnl);
        let available_balance = parse_overview_decimal(&account, "availableBalance")?;
        let maker_fee_rate = parse_overview_decimal(&fee, "makerCommissionRate")?;
        let taker_fee_rate = parse_overview_decimal(&fee, "takerCommissionRate")?;
        Ok(ExchangeAccountOverview {
            exchange: "binance".to_owned(),
            account_kind: Some(ExchangeAccountKind::Futures),
            maker_fee_rate,
            taker_fee_rate,
            total_equity,
            available_balance,
            unrealized_pnl,
            updated_at: Utc::now(),
        })
    }

    /// 查询币安现货账户概览，各币种余额按 USDT 价格折算。
    async fn spot_overview(
        &self,
        api_key: &str,
        api_secret: &str,
    ) -> Result<ExchangeAccountOverview, AppError> {
        let account = self
            .signed_get_value(
                &self.spot_base_url,
                BINANCE_SPOT_ACCOUNT_PATH,
                "",
                api_key,
                api_secret,
            )
            .await?;
        let balances = account
            .get("balances")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut total_equity = Decimal::ZERO;
        let mut available_balance = Decimal::ZERO;
        for balance in &balances {
            let asset = balance
                .get("asset")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_ascii_uppercase();
            if asset.is_empty() {
                continue;
            }
            let free = optional_overview_decimal(balance, "free")?.unwrap_or(Decimal::ZERO);
            let locked = optional_overview_decimal(balance, "locked")?.unwrap_or(Decimal::ZERO);
            if free.is_zero() && locked.is_zero() {
                continue;
            }
            let Some(price) = self.spot_price_usdt(&asset).await? else {
                tracing::warn!(asset = %asset, "skip binance spot asset without USDT price");
                continue;
            };
            total_equity += (free + locked) * price;
            available_balance += free * price;
        }
        let (maker_fee_rate, taker_fee_rate) = spot_fee_rates(&account)?;
        Ok(ExchangeAccountOverview {
            exchange: "binance".to_owned(),
            account_kind: Some(ExchangeAccountKind::Spot),
            maker_fee_rate,
            taker_fee_rate,
            total_equity,
            available_balance,
            // 现货持仓没有未实现盈亏概念。
            unrealized_pnl: Decimal::ZERO,
            updated_at: Utc::now(),
        })
    }

    /// 查询币种对 USDT 的现货价格；无交易对时稳定币按 1 折算。
    async fn spot_price_usdt(&self, asset: &str) -> Result<Option<Decimal>, AppError> {
        if asset == "USDT" {
            return Ok(Some(Decimal::ONE));
        }
        let symbol = format!("{asset}USDT");
        let url = format!(
            "{}{BINANCE_SPOT_TICKER_PRICE_PATH}?symbol={symbol}",
            self.spot_base_url
        );
        let response = self
            .client
            .client()
            .get(&url)
            .send()
            .await
            .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
        if response.status().is_success() {
            let payload = response
                .json::<Value>()
                .await
                .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
            if let Some(price) = optional_overview_decimal(&payload, "price")? {
                return Ok(Some(price));
            }
        }
        if SPOT_STABLE_ASSETS.contains(&asset) {
            return Ok(Some(Decimal::ONE));
        }
        Ok(None)
    }
}

/// 解析币安现货手续费率；优先使用 commissionRates，否则按 BPS 换算。
fn spot_fee_rates(account: &Value) -> Result<(Decimal, Decimal), AppError> {
    if let Some(rates) = account.get("commissionRates")
        && let Some(maker) = optional_overview_decimal(rates, "maker")?
        && let Some(taker) = optional_overview_decimal(rates, "taker")?
    {
        return Ok((maker, taker));
    }
    let bps = Decimal::from(10_000);
    let maker =
        optional_overview_decimal(account, "makerCommission")?.unwrap_or(Decimal::ZERO) / bps;
    let taker =
        optional_overview_decimal(account, "takerCommission")?.unwrap_or(Decimal::ZERO) / bps;
    Ok((maker, taker))
}

/// 币安 `positionRisk` 响应中本服务使用的字段。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BinancePositionRiskPayload {
    symbol: String,
    position_amt: String,
    entry_price: String,
    mark_price: String,
    #[serde(rename = "unRealizedProfit")]
    unrealized_profit: String,
    liquidation_price: String,
    leverage: String,
    notional: Option<String>,
}

/// 币安错误响应中的关键字段。
#[derive(Debug, Deserialize)]
struct BinanceErrorPayload {
    code: i64,
}

/// 把币安非成功响应映射为本地错误，认证/权限类错误转为可读的校验错误。
fn map_account_error(status: u16, body: &str) -> AppError {
    let code = serde_json::from_str::<BinanceErrorPayload>(body)
        .ok()
        .map(|payload| payload.code);
    if matches!(status, 401 | 403) || matches!(code, Some(-2014 | -2015 | -1022)) {
        return AppError::validation(Some("api_key"), ValidationIssue::BinanceCredentialsInvalid);
    }
    AppError::ExchangeUnavailable(anyhow::anyhow!(
        "binance account request failed with status {status}, code {code:?}"
    ))
}

/// 解析单条仓位记录；零仓位返回 `Ok(None)` 以过滤掉已平仓合约。
fn parse_position_risk(
    value: &Value,
    now: chrono::DateTime<Utc>,
) -> Result<Option<BinancePosition>, AppError> {
    let payload =
        serde_json::from_value::<BinancePositionRiskPayload>(value.clone()).map_err(|error| {
            AppError::ExchangeUnavailable(anyhow::anyhow!(
                "invalid binance position payload: {error}"
            ))
        })?;
    let amount = parse_scaled(&payload.position_amt)?;
    if amount.is_zero() {
        return Ok(None);
    }
    let side = if amount.is_sign_negative() {
        BinancePositionSide::Short
    } else {
        BinancePositionSide::Long
    };
    let quantity = absolute(amount);
    let mark_price = parse_scaled(&payload.mark_price)?;
    let notional = match &payload.notional {
        Some(raw) if !raw.trim().is_empty() => absolute(parse_scaled(raw)?),
        _ => parse_scaled(&(quantity * mark_price).to_string())?,
    };
    let leverage = payload
        .leverage
        .trim()
        .parse::<u32>()
        .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
    Ok(Some(BinancePosition {
        symbol: payload.symbol,
        side,
        quantity,
        entry_price: parse_scaled(&payload.entry_price)?,
        mark_price,
        notional,
        unrealized_pnl: parse_scaled(&payload.unrealized_profit)?,
        leverage,
        liquidation_price: parse_scaled(&payload.liquidation_price)?,
        updated_at: now,
    }))
}

fn parse_scaled(raw: &str) -> Result<Decimal, AppError> {
    let value = Decimal::from_str(raw.trim())
        .map_err(|error| AppError::ExchangeUnavailable(error.into()))?;
    Ok(value.round_dp(POSITION_SCALE))
}

fn absolute(value: Decimal) -> Decimal {
    if value.is_sign_negative() {
        -value
    } else {
        value
    }
}

fn map_overview_error(status: u16, body: &str) -> AppError {
    let value = serde_json::from_str::<Value>(body).ok();
    let code = value
        .as_ref()
        .and_then(|value| value.get("code"))
        .and_then(Value::as_i64);
    let message = value
        .as_ref()
        .and_then(|value| value.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let code = code
        .map(|code| code.to_string())
        .unwrap_or_else(|| format!("HTTP_{status}"));
    let message = if message.is_empty() {
        body.trim().chars().take(300).collect()
    } else {
        message
    };
    AppError::ExchangeAccountRejected { code, message }
}

fn parse_overview_decimal(value: &Value, field: &str) -> Result<Decimal, AppError> {
    optional_overview_decimal(value, field)?.ok_or_else(|| {
        AppError::ExchangeUnavailable(anyhow::anyhow!("missing binance field {field}"))
    })
}

fn optional_overview_decimal(value: &Value, field: &str) -> Result<Option<Decimal>, AppError> {
    let Some(raw) = value.get(field) else {
        return Ok(None);
    };
    let text = match raw {
        Value::String(text) => text.trim().to_owned(),
        Value::Number(number) => number.to_string(),
        Value::Null => return Ok(None),
        _ => {
            return Err(AppError::ExchangeUnavailable(anyhow::anyhow!(
                "invalid binance field {field}"
            )));
        }
    };
    if text.is_empty() {
        return Ok(None);
    }
    Decimal::from_str(&text)
        .map(Some)
        .map_err(|error| AppError::ExchangeUnavailable(error.into()))
}

/// 使用 HMAC-SHA256 对查询串签名并返回小写十六进制结果。
fn sign_query(api_secret: &str, query: &str) -> String {
    hex_encode(&hmac_sha256(api_secret.as_bytes(), query.as_bytes()))
}

/// 纯 Rust HMAC-SHA256 实现，避免为了单个签名逻辑引入额外依赖。
pub(super) fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut normalized_key = [0_u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key);
        normalized_key[..digest.len()].copy_from_slice(&digest);
    } else {
        normalized_key[..key.len()].copy_from_slice(key);
    }

    let mut inner_pad = [0x36_u8; BLOCK_SIZE];
    let mut outer_pad = [0x5c_u8; BLOCK_SIZE];
    for index in 0..BLOCK_SIZE {
        inner_pad[index] ^= normalized_key[index];
        outer_pad[index] ^= normalized_key[index];
    }

    let inner = Sha256::new()
        .chain_update(inner_pad)
        .chain_update(message)
        .finalize();
    let outer = Sha256::new()
        .chain_update(outer_pad)
        .chain_update(inner)
        .finalize();
    let mut output = [0_u8; 32];
    output.copy_from_slice(&outer);
    output
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    output
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use serde_json::json;

    use crate::error::{AppError, ValidationIssue};

    use super::super::BINANCE_EXCHANGE;
    use super::{hex_encode, hmac_sha256, map_account_error, parse_position_risk, spot_fee_rates};

    #[test]
    fn hmac_matches_rfc4231_test_vector() {
        let key = [0x0b_u8; 20];
        let digest = hmac_sha256(&key, b"Hi There");
        assert_eq!(
            hex_encode(&digest),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn parses_long_short_and_skips_zero_positions() {
        let now = Utc::now();
        let long = json!({
            "symbol": "BTCUSDT",
            "positionAmt": "0.010",
            "entryPrice": "50000.00",
            "markPrice": "51000.00",
            "unRealizedProfit": "10.00",
            "liquidationPrice": "0",
            "leverage": "20",
            "notional": "510.00"
        });
        let position = parse_position_risk(&long, now)
            .expect("long payload parses")
            .expect("non-zero position kept");
        assert_eq!(position.symbol, "BTCUSDT");
        assert_eq!(position.side.label(), "多");
        assert_eq!(position.quantity.normalize().to_string(), "0.01");
        assert_eq!(position.notional.normalize().to_string(), "510");
        assert_eq!(position.leverage, 20);

        let short = json!({
            "symbol": "ETHUSDT",
            "positionAmt": "-0.5",
            "entryPrice": "3000.00",
            "markPrice": "2900.00",
            "unRealizedProfit": "50.00",
            "liquidationPrice": "3500.00",
            "leverage": "10",
            "notional": "-1450.00"
        });
        let position = parse_position_risk(&short, now)
            .expect("short payload parses")
            .expect("non-zero position kept");
        assert_eq!(position.side.label(), "空");
        assert_eq!(position.quantity.normalize().to_string(), "0.5");
        assert_eq!(position.notional.normalize().to_string(), "1450");

        let zero = json!({
            "symbol": "SOLUSDT",
            "positionAmt": "0.000",
            "entryPrice": "0",
            "markPrice": "100",
            "unRealizedProfit": "0",
            "liquidationPrice": "0",
            "leverage": "5",
            "notional": "0"
        });
        assert!(
            parse_position_risk(&zero, now)
                .expect("zero payload parses")
                .is_none()
        );
    }

    #[test]
    fn maps_binance_auth_errors_to_validation_issue() {
        let error = map_account_error(400, r#"{"code":-2015,"msg":"Invalid API-key"}"#);
        assert!(matches!(
            error,
            AppError::Validation {
                field: Some("api_key"),
                issue: ValidationIssue::BinanceCredentialsInvalid
            }
        ));
        let error = map_account_error(500, "upstream error");
        assert!(matches!(error, AppError::ExchangeUnavailable(_)));
        assert_eq!(BINANCE_EXCHANGE, "binance");
    }

    #[test]
    fn parses_spot_fee_rates_from_commission_rates_and_bps_fallback() {
        let account = json!({
            "commissionRates": { "maker": "0.00100000", "taker": "0.00100000" },
            "makerCommission": 10,
            "takerCommission": 10
        });
        let (maker, taker) = spot_fee_rates(&account).expect("commissionRates parses");
        assert_eq!(maker.to_string(), "0.00100000");
        assert_eq!(taker.to_string(), "0.00100000");

        let legacy = json!({ "makerCommission": 10, "takerCommission": 15 });
        let (maker, taker) = spot_fee_rates(&legacy).expect("bps fallback parses");
        assert_eq!(maker.normalize().to_string(), "0.001");
        assert_eq!(taker.normalize().to_string(), "0.0015");
    }
}
