//! 策略回测服务（第一阶段：币安现货 BTC/USDT，1h/1d，只做多）。

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use crate::{
    error::{AppError, ValidationIssue},
    repository::{BacktestRepository, RepositoryError},
};
use trade_contract::models::backtest::{
    BacktestEquityPoint, BacktestMetrics, BacktestPage, BacktestResponse, BacktestSummary,
    BacktestTrade, CreateBacktestRequest, ListBacktestsQuery,
};
use trade_domain::models::backtest::BacktestRun;
use trade_domain::models::market::{ExchangeKline, KlineInterval};

use super::{ExchangeService, StrategyService, validation::validate_pagination};

const EXCHANGE: &str = "binance";

#[derive(Clone)]
struct CachedKline {
    exchange: String,
    symbol: String,
    interval: String,
    kline: ExchangeKline,
}

#[derive(Clone, Default)]
struct InMemoryBacktestRepository {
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

/// 策略回测领域服务。
#[derive(Clone)]
pub struct BacktestService {
    repository: Arc<dyn BacktestRepository>,
    exchange: ExchangeService,
    strategies: StrategyService,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Signal {
    Buy,
    Sell,
}

struct Position {
    entry_time: DateTime<Utc>,
    entry_price: Decimal,
    quantity: Decimal,
    cost: Decimal,
}

impl BacktestService {
    /// 创建使用进程内内存仓储的测试用回测服务。
    pub fn stub(exchange: ExchangeService, strategies: StrategyService) -> Self {
        Self::new(
            Arc::new(InMemoryBacktestRepository::default()),
            exchange,
            strategies,
        )
    }

    /// 使用仓储、行情服务和策略服务创建回测服务。
    pub(crate) fn new(
        repository: Arc<dyn BacktestRepository>,
        exchange: ExchangeService,
        strategies: StrategyService,
    ) -> Self {
        Self {
            repository,
            exchange,
            strategies,
        }
    }

    /// 校验请求、加载 K 线并执行策略回测。
    ///
    /// # Errors
    ///
    /// 参数非法、策略不存在、K 线拉取失败或策略类型不支持时返回错误。
    pub async fn run(&self, request: CreateBacktestRequest) -> Result<BacktestResponse, AppError> {
        if !matches!(
            request.interval,
            KlineInterval::OneHour | KlineInterval::OneDay
        ) {
            return Err(AppError::validation(
                "interval",
                ValidationIssue::BacktestIntervalInvalid,
            ));
        }
        if request.start_time >= request.end_time {
            return Err(AppError::validation(
                "start_time",
                ValidationIssue::BacktestTimeRangeInvalid,
            ));
        }
        let capital = request.initial_capital;
        let fee_rate = request.fee_rate;
        let slippage_rate = request.slippage_rate;
        let position_ratio = request.position_ratio;
        if capital <= Decimal::ZERO
            || fee_rate < Decimal::ZERO
            || fee_rate >= Decimal::ONE
            || slippage_rate < Decimal::ZERO
            || slippage_rate >= Decimal::ONE
            || position_ratio <= Decimal::ZERO
            || position_ratio > Decimal::ONE
        {
            return Err(AppError::validation(
                "initial_capital",
                ValidationIssue::BacktestParametersInvalid,
            ));
        }

        let strategy = self.strategies.get(request.strategy_id).await?;
        let symbol = normalize_backtest_symbol(&strategy.symbol)?;
        let interval_key = request.interval.as_str().to_owned();
        let klines = self
            .load_or_fetch_klines(
                &symbol,
                request.interval,
                request.start_time,
                request.end_time,
            )
            .await?;
        if klines.len() < 3 {
            return Err(AppError::validation(
                "start_time",
                ValidationIssue::BacktestTimeRangeInvalid,
            ));
        }

        let signals = build_signals(&strategy.strategy_type, &strategy.parameters, &klines)?;
        let (metrics, trades, equity_points) = simulate(
            &klines,
            &signals,
            capital,
            fee_rate,
            slippage_rate,
            position_ratio,
        );

        let id = Uuid::new_v4();
        let created_at = Utc::now();
        let response = BacktestResponse {
            id,
            strategy_id: strategy.id,
            strategy_name: strategy.name,
            strategy_type: strategy.strategy_type,
            symbol: strategy.symbol,
            interval: request.interval,
            start_time: request.start_time,
            end_time: request.end_time,
            created_at,
            metrics,
            trades,
            equity: equity_points,
        };
        let result_json = serde_json::to_string(&response).map_err(AppError::internal)?;
        let run = BacktestRun {
            id,
            strategy_id: response.strategy_id,
            strategy_name: response.strategy_name.clone(),
            strategy_type: response.strategy_type.clone(),
            symbol: response.symbol.clone(),
            interval: interval_key,
            start_time: request.start_time,
            end_time: request.end_time,
            initial_capital: capital,
            fee_rate,
            slippage_rate,
            position_ratio,
            result_json,
            created_at,
        };
        if let Err(error) = self.repository.save_run(run).await {
            tracing::warn!(error = %error, "failed to persist backtest run");
        }
        Ok(response)
    }

    /// 校验分页参数并查询回测历史摘要。
    ///
    /// # Errors
    ///
    /// 分页参数非法、仓储查询失败或历史结果 JSON 损坏时返回 [`AppError`]。
    pub async fn list(&self, query: ListBacktestsQuery) -> Result<BacktestPage, AppError> {
        let offset = validate_pagination(query.page, query.page_size)?;
        let (runs, total) = self
            .repository
            .list(i64::from(query.page_size), offset, query.strategy_id)
            .await
            .map_err(map_repository_error)?;
        let items = runs
            .iter()
            .map(parse_backtest_response)
            .map(|result| result.map(|response| BacktestSummary::from(&response)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(BacktestPage {
            items,
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    /// 按记录 ID 查询一次回测的完整结果。
    ///
    /// # Errors
    ///
    /// 记录不存在时返回 [`AppError::BacktestNotFound`]；仓储查询失败或历史
    /// 结果 JSON 损坏时返回内部错误。
    pub async fn get(&self, id: Uuid) -> Result<BacktestResponse, AppError> {
        let run = self
            .repository
            .find_by_id(id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::BacktestNotFound)?;
        parse_backtest_response(&run)
    }

    async fn load_or_fetch_klines(
        &self,
        symbol: &str,
        interval: KlineInterval,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<ExchangeKline>, AppError> {
        let interval_key = interval.as_str().to_owned();
        let cached = match self
            .repository
            .load_klines(
                EXCHANGE.to_owned(),
                symbol.to_owned(),
                interval_key.clone(),
                start,
                end,
            )
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(error = %error, "failed to load cached klines");
                Vec::new()
            }
        };
        let step_ms = match interval {
            KlineInterval::OneMinute => 60_000,
            KlineInterval::FiveMinutes => 300_000,
            KlineInterval::FifteenMinutes => 900_000,
            KlineInterval::OneHour => 3_600_000,
            KlineInterval::FourHours => 14_400_000,
            KlineInterval::OneDay => 86_400_000,
        };
        let start_ms = start.timestamp_millis();
        let end_ms = end.timestamp_millis();
        let covered = cached.len() >= 2
            && cached[0].open_time.timestamp_millis() <= start_ms + step_ms
            && cached[cached.len() - 1].open_time.timestamp_millis() >= end_ms - step_ms;
        if covered {
            return Ok(cached);
        }
        let fetched = self
            .exchange
            .historical_klines(symbol, interval, start, end)
            .await?;
        if let Err(error) = self
            .repository
            .save_klines(
                EXCHANGE.to_owned(),
                symbol.to_owned(),
                interval_key,
                fetched.clone(),
            )
            .await
        {
            tracing::warn!(error = %error, "failed to cache historical klines");
        }
        Ok(fetched)
    }
}

fn normalize_backtest_symbol(symbol: &str) -> Result<String, AppError> {
    let normalized = symbol.trim().replace('/', "-");
    super::validation::normalize_symbol(&normalized)
}

fn parse_backtest_response(run: &BacktestRun) -> Result<BacktestResponse, AppError> {
    serde_json::from_str(&run.result_json).map_err(|error| {
        AppError::internal(anyhow::Error::new(error).context(format!(
            "failed to decode stored backtest result {}",
            run.id
        )))
    })
}

fn map_repository_error(error: RepositoryError) -> AppError {
    match error {
        RepositoryError::Conflict => {
            AppError::internal(anyhow::anyhow!("unexpected backtest repository conflict"))
        }
        RepositoryError::Database(error) => AppError::internal(error),
    }
}

fn param_f32(parameters: &Value, key: &str, default: f32) -> f32 {
    parameters
        .get(key)
        .and_then(Value::as_f64)
        .map(|value| value as f32)
        .unwrap_or(default)
}

fn param_usize(parameters: &Value, key: &str, default: usize) -> usize {
    parameters
        .get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(default)
}

fn build_signals(
    strategy_type: &str,
    parameters: &Value,
    klines: &[ExchangeKline],
) -> Result<Vec<Option<Signal>>, AppError> {
    let closes: Vec<f32> = klines.iter().map(|k| decimal_f32(k.close)).collect();
    let highs: Vec<f32> = klines.iter().map(|k| decimal_f32(k.high)).collect();
    let lows: Vec<f32> = klines.iter().map(|k| decimal_f32(k.low)).collect();
    let n = klines.len();
    let mut signals = vec![None; n];
    match strategy_type {
        "MA_CROSS" => {
            let fast = param_usize(parameters, "fast", 5);
            let slow = param_usize(parameters, "slow", 20);
            if fast == 0 || slow == 0 || fast >= slow {
                return Err(AppError::validation(
                    "parameters",
                    ValidationIssue::BacktestParametersInvalid,
                ));
            }
            let fast_ma = sma(&closes, fast);
            let slow_ma = sma(&closes, slow);
            for i in 1..n {
                if let (Some(f0), Some(f1), Some(s0), Some(s1)) =
                    (fast_ma[i - 1], fast_ma[i], slow_ma[i - 1], slow_ma[i])
                {
                    if f0 <= s0 && f1 > s1 {
                        signals[i] = Some(Signal::Buy);
                    } else if f0 >= s0 && f1 < s1 {
                        signals[i] = Some(Signal::Sell);
                    }
                }
            }
        }
        "MACD_RSI" => {
            let fast = param_usize(parameters, "macd_fast", 12).max(1);
            let slow = param_usize(parameters, "macd_slow", 26).max(2);
            if fast >= slow {
                return Err(AppError::validation(
                    "parameters",
                    ValidationIssue::BacktestParametersInvalid,
                ));
            }
            let signal_period = param_usize(parameters, "macd_signal", 9).max(1);
            let rsi_period = param_usize(parameters, "rsi_period", 14).max(2);
            let rsi_long_min = param_f32(parameters, "rsi_long_min", 50.0);
            let rsi_exit = param_f32(parameters, "rsi_exit", 75.0);
            let fast_ema = ema(&closes, fast);
            let slow_ema = ema(&closes, slow);
            let dif: Vec<f32> = fast_ema.iter().zip(&slow_ema).map(|(a, b)| a - b).collect();
            let dea = ema(&dif, signal_period);
            let rsi = rsi(&closes, rsi_period);
            for i in 1..n {
                let (d0, d1, e0, e1) = (dif[i - 1], dif[i], dea[i - 1], dea[i]);
                if d0 <= e0 && d1 > e1 && rsi[i].is_some_and(|r| r >= rsi_long_min) {
                    signals[i] = Some(Signal::Buy);
                } else if (d0 >= e0 && d1 < e1) || rsi[i].is_some_and(|r| r >= rsi_exit) {
                    signals[i] = Some(Signal::Sell);
                }
            }
        }
        "BOLLINGER" => {
            let period = param_usize(parameters, "period", 20).max(2);
            let deviation = param_f32(parameters, "deviation", 2.0);
            let (middle, upper, lower) = bollinger(&closes, period, deviation);
            for i in 1..n {
                if let (Some(l0), Some(l1), Some(m1)) = (lower[i - 1], lower[i], middle[i]) {
                    if closes[i - 1] >= l0 && closes[i] < l1 {
                        signals[i] = Some(Signal::Buy);
                    } else if closes[i] >= m1 && closes[i - 1] < middle[i - 1].unwrap_or(m1) {
                        signals[i] = Some(Signal::Sell);
                    }
                }
            }
            let _ = upper;
        }
        "SUPERTREND" => {
            let atr_period = param_usize(parameters, "atr_period", 10).max(2);
            let factor = param_f32(parameters, "factor", 3.0);
            let trend = supertrend(&highs, &lows, &closes, atr_period, factor);
            for i in 1..n {
                if trend[i - 1] == Some(false) && trend[i] == Some(true) {
                    signals[i] = Some(Signal::Buy);
                } else if trend[i - 1] == Some(true) && trend[i] == Some(false) {
                    signals[i] = Some(Signal::Sell);
                }
            }
        }
        _ => {
            return Err(AppError::validation(
                "strategy_type",
                ValidationIssue::BacktestStrategyUnsupported,
            ));
        }
    }
    Ok(signals)
}

fn simulate(
    klines: &[ExchangeKline],
    signals: &[Option<Signal>],
    initial_capital: Decimal,
    fee_rate: Decimal,
    slippage_rate: Decimal,
    position_ratio: Decimal,
) -> (
    BacktestMetrics,
    Vec<BacktestTrade>,
    Vec<BacktestEquityPoint>,
) {
    let mut cash = initial_capital;
    let mut position: Option<Position> = None;
    let mut trades = Vec::new();
    let mut equities = Vec::with_capacity(klines.len());
    let mut pending: Option<Signal> = None;
    let mut peak = initial_capital;
    let mut max_drawdown = Decimal::ZERO;

    for (index, bar) in klines.iter().enumerate() {
        if let Some(action) = pending.take() {
            match action {
                Signal::Buy if position.is_none() => {
                    let invest = cash * position_ratio;
                    if invest > Decimal::ZERO {
                        let price = bar.open * (Decimal::ONE + slippage_rate);
                        let fee = invest * fee_rate;
                        let quantity = (invest - fee) / price;
                        if quantity > Decimal::ZERO {
                            position = Some(Position {
                                entry_time: bar.open_time,
                                entry_price: price,
                                quantity,
                                cost: invest,
                            });
                            cash -= invest;
                        }
                    }
                }
                Signal::Sell => {
                    if let Some(pos) = position.take() {
                        cash += close_position(
                            &mut trades,
                            pos,
                            bar.open_time,
                            bar.open,
                            slippage_rate,
                            fee_rate,
                        );
                    }
                }
                _ => {}
            }
        }
        let equity = cash
            + position
                .as_ref()
                .map_or(Decimal::ZERO, |pos| pos.quantity * bar.close);
        peak = peak.max(equity);
        if peak > Decimal::ZERO {
            let drawdown = (peak - equity) / peak * Decimal::from(100);
            max_drawdown = max_drawdown.max(drawdown);
        }
        equities.push((bar.open_time, equity));
        if let Some(signal) = signals[index] {
            pending = Some(signal);
        }
    }
    if let Some(pos) = position.take()
        && let Some(last) = klines.last()
    {
        cash += close_position(
            &mut trades,
            pos,
            last.open_time,
            last.close,
            slippage_rate,
            fee_rate,
        );
        if let Some(last_equity) = equities.last_mut() {
            last_equity.1 = cash;
        }
    }
    let final_equity = cash;
    let total_return_pct = if initial_capital.is_zero() {
        Decimal::ZERO
    } else {
        (final_equity - initial_capital) / initial_capital * Decimal::from(100)
    };
    let wins = trades
        .iter()
        .filter(|trade| trade.pnl > Decimal::ZERO)
        .count();
    let win_rate_pct = if trades.is_empty() {
        Decimal::ZERO
    } else {
        Decimal::from(wins as u64) / Decimal::from(trades.len() as u64) * Decimal::from(100)
    };
    let stride = (equities.len() / 400).max(1);
    let downsampled = equities
        .into_iter()
        .enumerate()
        .filter(|(index, _)| index % stride == 0)
        .map(|(_, (timestamp, equity))| BacktestEquityPoint { timestamp, equity })
        .collect();
    (
        BacktestMetrics {
            final_equity,
            total_return_pct: total_return_pct.round_dp(2),
            max_drawdown_pct: max_drawdown.round_dp(2),
            win_rate_pct: win_rate_pct.round_dp(2),
            trade_count: trades.len() as u32,
        },
        trades,
        downsampled,
    )
}

fn close_position(
    trades: &mut Vec<BacktestTrade>,
    pos: Position,
    exit_time: DateTime<Utc>,
    raw_price: Decimal,
    slippage_rate: Decimal,
    fee_rate: Decimal,
) -> Decimal {
    let exit_price = raw_price * (Decimal::ONE - slippage_rate);
    let proceeds = pos.quantity * exit_price;
    let fee = proceeds * fee_rate;
    let net = proceeds - fee;
    let pnl = net - pos.cost;
    let return_pct = if pos.cost.is_zero() {
        Decimal::ZERO
    } else {
        pnl / pos.cost * Decimal::from(100)
    };
    trades.push(BacktestTrade {
        entry_time: pos.entry_time,
        exit_time,
        entry_price: pos.entry_price,
        exit_price,
        quantity: pos.quantity,
        pnl,
        return_pct: return_pct.round_dp(2),
    });
    net
}

fn decimal_f32(value: Decimal) -> f32 {
    value.to_string().parse::<f32>().unwrap_or_default()
}

fn sma(values: &[f32], period: usize) -> Vec<Option<f32>> {
    let mut result = vec![None; values.len()];
    if period == 0 {
        return result;
    }
    let mut sum = 0.0_f32;
    for (index, value) in values.iter().enumerate() {
        sum += *value;
        if index >= period {
            sum -= values[index - period];
        }
        if index + 1 >= period {
            result[index] = Some(sum / period as f32);
        }
    }
    result
}

fn ema(values: &[f32], period: usize) -> Vec<f32> {
    if values.is_empty() || period == 0 {
        return Vec::new();
    }
    let alpha = 2.0 / (period as f32 + 1.0);
    let mut result = Vec::with_capacity(values.len());
    let mut previous = values[0];
    for (index, value) in values.iter().copied().enumerate() {
        previous = if index == 0 {
            value
        } else {
            alpha * value + (1.0 - alpha) * previous
        };
        result.push(previous);
    }
    result
}

fn rsi(closes: &[f32], period: usize) -> Vec<Option<f32>> {
    let mut result = vec![None; closes.len()];
    if period == 0 || closes.len() <= period {
        return result;
    }
    let mut avg_gain = 0.0_f32;
    let mut avg_loss = 0.0_f32;
    for i in 1..closes.len() {
        let change = closes[i] - closes[i - 1];
        let gain = change.max(0.0);
        let loss = (-change).max(0.0);
        if i <= period {
            avg_gain += gain / period as f32;
            avg_loss += loss / period as f32;
        } else {
            avg_gain = (avg_gain * (period as f32 - 1.0) + gain) / period as f32;
            avg_loss = (avg_loss * (period as f32 - 1.0) + loss) / period as f32;
        }
        if i >= period {
            if avg_gain <= 0.0 && avg_loss <= 0.0 {
                result[i] = Some(50.0);
            } else if avg_loss <= 0.0 {
                result[i] = Some(100.0);
            } else {
                let rs = avg_gain / avg_loss;
                result[i] = Some(100.0 - 100.0 / (1.0 + rs));
            }
        }
    }
    result
}

type BollingerBands = (Vec<Option<f32>>, Vec<Option<f32>>, Vec<Option<f32>>);

fn bollinger(closes: &[f32], period: usize, deviation: f32) -> BollingerBands {
    let middle = sma(closes, period);
    let mut upper = vec![None; closes.len()];
    let mut lower = vec![None; closes.len()];
    for i in 0..closes.len() {
        if i + 1 < period {
            continue;
        }
        let window = &closes[i + 1 - period..=i];
        let mean = middle[i].unwrap_or_default();
        let variance = window.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / period as f32;
        let std = variance.sqrt();
        upper[i] = Some(mean + deviation * std);
        lower[i] = Some(mean - deviation * std);
    }
    (middle, upper, lower)
}

fn atr(highs: &[f32], lows: &[f32], closes: &[f32], period: usize) -> Vec<Option<f32>> {
    let mut result = vec![None; closes.len()];
    if period == 0 || closes.len() <= period {
        return result;
    }
    let mut trs = vec![0.0_f32; closes.len()];
    for i in 1..closes.len() {
        let high_low = highs[i] - lows[i];
        let high_close = (highs[i] - closes[i - 1]).abs();
        let low_close = (lows[i] - closes[i - 1]).abs();
        trs[i] = high_low.max(high_close).max(low_close);
    }
    let mut prev = trs[1..=period].iter().sum::<f32>() / period as f32;
    result[period] = Some(prev);
    for i in period + 1..closes.len() {
        prev = (prev * (period as f32 - 1.0) + trs[i]) / period as f32;
        result[i] = Some(prev);
    }
    result
}

fn supertrend(
    highs: &[f32],
    lows: &[f32],
    closes: &[f32],
    period: usize,
    factor: f32,
) -> Vec<Option<bool>> {
    let atr_values = atr(highs, lows, closes, period);
    let mut result = vec![None; closes.len()];
    let mut upper = vec![0.0_f32; closes.len()];
    let mut lower = vec![0.0_f32; closes.len()];
    let mut trend_up: Option<bool> = None;
    for i in 0..closes.len() {
        let Some(atr_value) = atr_values[i] else {
            continue;
        };
        let hl2 = (highs[i] + lows[i]) / 2.0;
        let basic_upper = hl2 + factor * atr_value;
        let basic_lower = hl2 - factor * atr_value;
        upper[i] = if i == 0 {
            basic_upper
        } else {
            if basic_upper < upper[i - 1] || closes[i - 1] > upper[i - 1] {
                basic_upper
            } else {
                upper[i - 1]
            }
        };
        lower[i] = if i == 0 {
            basic_lower
        } else {
            if basic_lower > lower[i - 1] || closes[i - 1] < lower[i - 1] {
                basic_lower
            } else {
                lower[i - 1]
            }
        };
        let previous = trend_up.unwrap_or(true);
        let next = if previous {
            closes[i] >= lower[i]
        } else {
            closes[i] > upper[i]
        };
        trend_up = Some(next);
        result[i] = Some(next);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::parse_backtest_response;
    use crate::error::AppError;
    use chrono::Utc;
    use rust_decimal::Decimal;
    use trade_domain::models::backtest::BacktestRun;
    use uuid::Uuid;

    #[test]
    fn rejects_corrupt_stored_result_json_without_exposing_details() {
        let now = Utc::now();
        let run = BacktestRun {
            id: Uuid::new_v4(),
            strategy_id: Uuid::new_v4(),
            strategy_name: "Broken".to_owned(),
            strategy_type: "MA_CROSS".to_owned(),
            symbol: "BTC-USDT".to_owned(),
            interval: "1h".to_owned(),
            start_time: now,
            end_time: now,
            initial_capital: Decimal::new(10000, 0),
            fee_rate: Decimal::new(10, 4),
            slippage_rate: Decimal::new(5, 4),
            position_ratio: Decimal::ONE,
            result_json: "{not valid json".to_owned(),
            created_at: now,
        };

        let error = parse_backtest_response(&run).expect_err("corrupt JSON should fail");
        assert!(matches!(error, AppError::Internal(_)));
        assert_eq!(error.to_string(), "internal server error");
    }
}
