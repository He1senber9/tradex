//! 交易所私有账户查询与收益历史缓存子服务。
//!
//! 负责凭证字段校验、账户概览/仓位查询委托，以及收益事件的同步分片锁、
//! 缓存读写和失败降级。所有交易所凭证只参与本次上游请求，不落库。

use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::Arc,
};

use chrono::Utc;

use crate::{
    error::{AppError, ValidationIssue},
    repository::profit_history_repository::ProfitHistoryStore,
};
use trade_contract::models::{
    binance::{BinanceAccountPositionsRequest, BinancePositionList},
    exchange_account::{
        ExchangeAccountOverview, ExchangeAccountOverviewRequest, ExchangeEgressIp,
        ExchangeProfitHistory, ExchangeProfitHistoryRequest,
    },
};
use trade_domain::models::exchange_account::{
    ExchangeAccountProvider, ExchangeProfitDailyPoint, ExchangeProfitEvent, ExchangeProfitRange,
};

use super::{
    BINANCE_EXCHANGE, ExchangeAccountSource, MAX_BINANCE_CREDENTIAL_LEN,
    PROFIT_HISTORY_SYNC_TTL_SECONDS, PROFIT_SYNC_LOCK_SHARDS, ProfitHistoryOwner, events_to_tuples,
    floor_day_utc, profit_history,
};

/// 交易所私有账户与收益缓存查询的内部委托服务。
#[derive(Clone)]
pub(super) struct AccountProxyService {
    account: Arc<dyn ExchangeAccountSource>,
    profit_store: Arc<dyn ProfitHistoryStore>,
    sync_locks: Arc<[tokio::sync::Mutex<()>]>,
}

impl AccountProxyService {
    /// 使用账户数据源与收益缓存仓储创建账户代理子服务。
    pub(super) fn new(
        account: Arc<dyn ExchangeAccountSource>,
        profit_store: Arc<dyn ProfitHistoryStore>,
    ) -> Self {
        Self {
            account,
            profit_store,
            sync_locks: std::iter::repeat_with(|| tokio::sync::Mutex::new(()))
                .take(PROFIT_SYNC_LOCK_SHARDS)
                .collect::<Vec<_>>()
                .into(),
        }
    }

    /// 注入按账户维度的收益打点缓存仓储。
    pub(super) fn set_profit_store(&mut self, store: Arc<dyn ProfitHistoryStore>) {
        self.profit_store = store;
    }

    /// 按归属主体、账户和交易所映射到固定分片锁，避免锁表随请求无限增长。
    fn account_sync_lock(
        &self,
        owner_key: &str,
        account_id: uuid::Uuid,
        exchange: &str,
    ) -> &tokio::sync::Mutex<()> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        owner_key.hash(&mut hasher);
        account_id.hash(&mut hasher);
        exchange.hash(&mut hasher);
        let index = hasher.finish() as usize % self.sync_locks.len();
        &self.sync_locks[index]
    }

    /// 使用调用方提供的 API 凭证查询币安合约账户当前仓位。
    ///
    /// 凭证仅用于本次上游签名请求，不落库、不写日志。
    ///
    /// # Errors
    ///
    /// API Key/Secret 为空或过长时返回校验错误；凭证无效或无权限时返回
    /// [`ValidationIssue::BinanceCredentialsInvalid`] 校验错误；上游不可达时
    /// 返回 [`AppError::ExchangeUnavailable`]。
    pub(super) async fn binance_positions(
        &self,
        request: BinanceAccountPositionsRequest,
    ) -> Result<BinancePositionList, AppError> {
        let api_key = request.api_key.trim().to_owned();
        if api_key.is_empty() || api_key.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_key",
                ValidationIssue::BinanceApiKeyInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let api_secret = request.api_secret.trim().to_owned();
        if api_secret.is_empty() || api_secret.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_secret",
                ValidationIssue::BinanceApiSecretInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }

        let positions = self.account.binance_positions(api_key, api_secret).await?;
        let total_notional = positions.iter().map(|position| position.notional).sum();
        let total_unrealized_pnl = positions
            .iter()
            .map(|position| position.unrealized_pnl)
            .sum();
        Ok(BinancePositionList {
            exchange: BINANCE_EXCHANGE.to_owned(),
            positions,
            total_notional,
            total_unrealized_pnl,
            updated_at: Utc::now(),
        })
    }

    /// 查询交易所子账户手续费率与账户收益概览。
    ///
    /// 凭证仅用于本次上游签名请求，不落库、不写日志。
    ///
    /// # Errors
    ///
    /// API Key/Secret/Passphrase 为空或过长时返回校验错误；凭证无效或缺少权限时
    /// 返回 [`ValidationIssue::ExchangeCredentialsInvalid`]；上游不可达时返回
    /// [`AppError::ExchangeUnavailable`]。
    pub(super) async fn account_overview(
        &self,
        request: ExchangeAccountOverviewRequest,
    ) -> Result<ExchangeAccountOverview, AppError> {
        let api_key = request.api_key.trim().to_owned();
        if api_key.is_empty() || api_key.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_key",
                ValidationIssue::ExchangeApiKeyInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let api_secret = request.api_secret.trim().to_owned();
        if api_secret.is_empty() || api_secret.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_secret",
                ValidationIssue::ExchangeApiSecretInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let passphrase = request.passphrase.trim().to_owned();
        if request.exchange == ExchangeAccountProvider::Okx
            && (passphrase.is_empty() || passphrase.len() > MAX_BINANCE_CREDENTIAL_LEN)
        {
            return Err(AppError::validation(
                "passphrase",
                ValidationIssue::ExchangePassphraseInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        self.account
            .account_overview(ExchangeAccountOverviewRequest {
                exchange: request.exchange,
                account_kind: request.account_kind,
                api_key,
                api_secret,
                passphrase,
            })
            .await
    }

    /// 查询当前访问交易所使用的出口 IP。
    ///
    /// # Errors
    ///
    /// 出口 IP 探测服务不可达或响应异常时返回 [`AppError::ExchangeUnavailable`]。
    pub(super) async fn egress_ip(&self) -> Result<ExchangeEgressIp, AppError> {
        self.account.egress_ip().await
    }

    /// 查询交易所子账户收益波动历史。
    ///
    /// 凭证仅用于本次上游签名请求，不落库、不写日志。收益缓存按 `owner`
    /// 隔离，不同调用主体即使传入相同 `account_id` 也不会互相读写缓存。
    ///
    /// # Errors
    ///
    /// API Key/Secret/Passphrase 为空或过长时返回校验错误；交易所拒绝请求、
    /// 上游不可达或响应异常时返回相应错误。
    pub(super) async fn profit_history(
        &self,
        request: ExchangeProfitHistoryRequest,
        owner: ProfitHistoryOwner,
    ) -> Result<ExchangeProfitHistory, AppError> {
        let api_key = request.api_key.trim().to_owned();
        if api_key.is_empty() || api_key.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_key",
                ValidationIssue::ExchangeApiKeyInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let api_secret = request.api_secret.trim().to_owned();
        if api_secret.is_empty() || api_secret.len() > MAX_BINANCE_CREDENTIAL_LEN {
            return Err(AppError::validation(
                "api_secret",
                ValidationIssue::ExchangeApiSecretInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let passphrase = request.passphrase.trim().to_owned();
        if request.exchange == ExchangeAccountProvider::Okx
            && (passphrase.is_empty() || passphrase.len() > MAX_BINANCE_CREDENTIAL_LEN)
        {
            return Err(AppError::validation(
                "passphrase",
                ValidationIssue::ExchangePassphraseInvalid {
                    max: MAX_BINANCE_CREDENTIAL_LEN,
                },
            ));
        }
        let exchange_key = request.exchange.as_str().to_owned();
        let owner_key = owner.cache_key();
        let range = request.range;
        let account_kind = request.account_kind;
        let now = Utc::now();

        if let Some(account_id) = request.account_id {
            // 同一归属主体与账户的收益同步串行化，避免并发点击多个时间范围重复拉取交易所数据。
            let sync_lock = self.account_sync_lock(&owner_key, account_id, &exchange_key);
            let _sync_guard = sync_lock.lock().await;
            let buckets = profit_history::profit_buckets(range, now);
            let needed_start = buckets[0].0;
            let needed_end = buckets.last().map_or(now, |(_, end)| *end);
            let synced_at = match self
                .profit_store
                .load_synced_at(owner_key.clone(), account_id, exchange_key.clone())
                .await
            {
                Ok(synced_at) => synced_at,
                Err(error) => {
                    tracing::warn!(error = %error, "failed to load profit sync time");
                    None
                }
            };

            let cached_daily = if range != ExchangeProfitRange::Day {
                match self
                    .profit_store
                    .load_daily_points(
                        owner_key.clone(),
                        account_id,
                        exchange_key.clone(),
                        needed_start.date_naive(),
                        needed_end.date_naive(),
                    )
                    .await
                {
                    Ok(points) => points,
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to load cached daily profit points");
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            };
            if range != ExchangeProfitRange::Day
                && (synced_at.is_some() || !cached_daily.is_empty())
            {
                let daily_tuples: Vec<_> = cached_daily
                    .iter()
                    .map(|point| (point.date, point.profit))
                    .collect();
                return Ok(profit_history::build_profit_history_from_daily(
                    &exchange_key,
                    range,
                    &buckets,
                    &daily_tuples,
                ));
            }

            let cached_events = if range == ExchangeProfitRange::Day {
                match self
                    .profit_store
                    .load_events(
                        owner_key.clone(),
                        account_id,
                        exchange_key.clone(),
                        needed_start,
                        now,
                    )
                    .await
                {
                    Ok(events) => events,
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to load cached profit events");
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            };
            if range == ExchangeProfitRange::Day
                && synced_at.is_some_and(|time| {
                    now.signed_duration_since(time).num_seconds() < PROFIT_HISTORY_SYNC_TTL_SECONDS
                })
            {
                return Ok(profit_history::build_profit_history(
                    &exchange_key,
                    range,
                    &buckets,
                    events_to_tuples(cached_events),
                ));
            }

            let year_start = profit_history::profit_buckets(ExchangeProfitRange::Year, now)[0].0;
            let fetch_start =
                synced_at.map_or(year_start, |time| floor_day_utc(time).max(year_start));
            return match self
                .account
                .profit_events(
                    request.exchange,
                    account_kind,
                    api_key,
                    api_secret,
                    passphrase,
                    fetch_start,
                    now,
                )
                .await
            {
                Ok(new_events) => {
                    let mut daily_map: BTreeMap<chrono::NaiveDate, rust_decimal::Decimal> =
                        BTreeMap::new();
                    for event in &new_events {
                        *daily_map
                            .entry(event.timestamp.date_naive())
                            .or_insert(rust_decimal::Decimal::ZERO) += event.amount;
                    }
                    let daily_points: Vec<ExchangeProfitDailyPoint> = daily_map
                        .into_iter()
                        .map(|(date, profit)| ExchangeProfitDailyPoint { date, profit })
                        .collect();
                    let recent_cutoff = now - chrono::Duration::days(7);
                    let recent_events: Vec<ExchangeProfitEvent> = new_events
                        .into_iter()
                        .filter(|event| event.timestamp >= recent_cutoff)
                        .collect();
                    if let Err(error) = self
                        .profit_store
                        .save_events(
                            owner_key.clone(),
                            account_id,
                            exchange_key.clone(),
                            recent_events.clone(),
                        )
                        .await
                    {
                        tracing::warn!(error = %error, "failed to persist recent profit events");
                    }
                    if let Err(error) = self
                        .profit_store
                        .save_daily_points(
                            owner_key.clone(),
                            account_id,
                            exchange_key.clone(),
                            daily_points.clone(),
                        )
                        .await
                    {
                        tracing::warn!(error = %error, "failed to persist daily profit points");
                    }
                    if let Err(error) = self
                        .profit_store
                        .save_synced_at(owner_key.clone(), account_id, exchange_key.clone(), now)
                        .await
                    {
                        tracing::warn!(error = %error, "failed to persist profit sync time");
                    }

                    if range == ExchangeProfitRange::Day {
                        let merged = self
                            .profit_store
                            .load_events(
                                owner_key.clone(),
                                account_id,
                                exchange_key.clone(),
                                needed_start,
                                now,
                            )
                            .await
                            .unwrap_or(recent_events);
                        Ok(profit_history::build_profit_history(
                            &exchange_key,
                            range,
                            &buckets,
                            events_to_tuples(merged),
                        ))
                    } else {
                        let daily = self
                            .profit_store
                            .load_daily_points(
                                owner_key.clone(),
                                account_id,
                                exchange_key.clone(),
                                needed_start.date_naive(),
                                needed_end.date_naive(),
                            )
                            .await
                            .unwrap_or(daily_points);
                        let daily_tuples: Vec<_> = daily
                            .iter()
                            .map(|point| (point.date, point.profit))
                            .collect();
                        Ok(profit_history::build_profit_history_from_daily(
                            &exchange_key,
                            range,
                            &buckets,
                            &daily_tuples,
                        ))
                    }
                }
                Err(error) => {
                    if range == ExchangeProfitRange::Day
                        && (synced_at.is_some() || !cached_events.is_empty())
                    {
                        tracing::warn!(
                            error = %error,
                            "exchange profit events failed, using cached intraday events"
                        );
                        Ok(profit_history::build_profit_history(
                            &exchange_key,
                            range,
                            &buckets,
                            events_to_tuples(cached_events),
                        ))
                    } else if range != ExchangeProfitRange::Day
                        && (synced_at.is_some() || !cached_daily.is_empty())
                    {
                        tracing::warn!(
                            error = %error,
                            "exchange profit events failed, using cached daily points"
                        );
                        let daily_tuples: Vec<_> = cached_daily
                            .iter()
                            .map(|point| (point.date, point.profit))
                            .collect();
                        Ok(profit_history::build_profit_history_from_daily(
                            &exchange_key,
                            range,
                            &buckets,
                            &daily_tuples,
                        ))
                    } else {
                        Err(error)
                    }
                }
            };
        }

        let fetch_request = ExchangeProfitHistoryRequest {
            account_id: None,
            exchange: request.exchange,
            account_kind,
            api_key,
            api_secret,
            passphrase,
            range,
        };
        self.account.profit_history(fetch_request).await
    }
}
