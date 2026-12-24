//! 策略回测运行记录领域模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
/// 持久化在 `bus_backtest_runs` 中的一次回测运行记录。
///
/// `result_json` 保存完整 `BacktestResponse` 的 JSON 文本；领域层保持传输
/// 契约无关，因此以原始 JSON 字符串承载。
pub struct BacktestRun {
    /// 回测记录唯一标识。
    pub id: Uuid,
    /// 发起回测的策略实例 ID。
    pub strategy_id: Uuid,
    /// 回测时的策略名称快照。
    pub strategy_name: String,
    /// 回测时的策略类型快照。
    pub strategy_type: String,
    /// 回测交易对。
    pub symbol: String,
    /// K 线周期文本，例如 `1h`、`1d`。
    pub interval: String,
    /// 回测开始时间（UTC）。
    pub start_time: DateTime<Utc>,
    /// 回测结束时间（UTC）。
    pub end_time: DateTime<Utc>,
    /// 初始资金。
    pub initial_capital: Decimal,
    /// 单边手续费率。
    pub fee_rate: Decimal,
    /// 单边滑点率。
    pub slippage_rate: Decimal,
    /// 每次开仓使用的资金比例。
    pub position_ratio: Decimal,
    /// 完整回测结果 JSON 文本。
    pub result_json: String,
    /// 记录创建时间（UTC）。
    pub created_at: DateTime<Utc>,
}
