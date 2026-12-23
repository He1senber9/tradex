//! 策略回测请求与结果模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use trade_domain::models::market::KlineInterval;

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 创建回测任务的请求体。
pub struct CreateBacktestRequest {
    /// 策略实例 ID。
    pub strategy_id: Uuid,
    /// K 线周期，目前支持 1h 和 1d。
    pub interval: KlineInterval,
    /// 回测开始时间（UTC）。
    pub start_time: DateTime<Utc>,
    /// 回测结束时间（UTC）。
    pub end_time: DateTime<Utc>,
    /// 初始资金。
    pub initial_capital: Decimal,
    /// 单边手续费率，例如 0.001 表示 0.1%。
    #[serde(default = "default_fee_rate")]
    pub fee_rate: Decimal,
    /// 单边滑点率，例如 0.0005 表示 0.05%。
    #[serde(default = "default_slippage_rate")]
    pub slippage_rate: Decimal,
    /// 每次开仓使用的资金比例，范围 (0, 1]。
    #[serde(default = "default_position_ratio")]
    pub position_ratio: Decimal,
}

fn default_fee_rate() -> Decimal {
    Decimal::new(10, 4)
}

fn default_slippage_rate() -> Decimal {
    Decimal::new(5, 4)
}

fn default_position_ratio() -> Decimal {
    Decimal::ONE
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 回测核心指标。
pub struct BacktestMetrics {
    /// 最终权益。
    pub final_equity: Decimal,
    /// 总收益率（百分比）。
    pub total_return_pct: Decimal,
    /// 最大回撤（百分比）。
    pub max_drawdown_pct: Decimal,
    /// 胜率（百分比）。
    pub win_rate_pct: Decimal,
    /// 已平仓交易次数。
    pub trade_count: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 回测交易明细。
pub struct BacktestTrade {
    /// 开仓时间。
    pub entry_time: DateTime<Utc>,
    /// 平仓时间。
    pub exit_time: DateTime<Utc>,
    /// 开仓价格。
    pub entry_price: Decimal,
    /// 平仓价格。
    pub exit_price: Decimal,
    /// 持仓数量。
    pub quantity: Decimal,
    /// 交易净盈亏。
    pub pnl: Decimal,
    /// 收益率百分比。
    pub return_pct: Decimal,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 权益曲线点。
pub struct BacktestEquityPoint {
    /// 时间点。
    pub timestamp: DateTime<Utc>,
    /// 权益值。
    pub equity: Decimal,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 回测执行结果。
pub struct BacktestResponse {
    /// 回测记录 ID。
    pub id: Uuid,
    /// 策略实例 ID。
    pub strategy_id: Uuid,
    /// 策略实例名称。
    pub strategy_name: String,
    /// 策略类型。
    pub strategy_type: String,
    /// 交易对。
    pub symbol: String,
    /// K 线周期。
    pub interval: KlineInterval,
    /// 回测开始时间。
    pub start_time: DateTime<Utc>,
    /// 回测结束时间。
    pub end_time: DateTime<Utc>,
    /// 创建时间。
    pub created_at: DateTime<Utc>,
    /// 回测核心指标。
    pub metrics: BacktestMetrics,
    /// 交易明细。
    pub trades: Vec<BacktestTrade>,
    /// 权益曲线。
    pub equity: Vec<BacktestEquityPoint>,
}
