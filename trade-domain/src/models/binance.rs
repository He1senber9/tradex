//! 币安账户仓位领域模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
/// 币安合约仓位方向。
pub enum BinancePositionSide {
    /// 多头仓位。
    Long,
    /// 空头仓位。
    Short,
}

impl BinancePositionSide {
    /// 返回中文展示名称。
    pub const fn label(self) -> &'static str {
        match self {
            Self::Long => "多",
            Self::Short => "空",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 币安合约账户中的单个非零仓位。
pub struct BinancePosition {
    /// 币安合约交易对，例如 `BTCUSDT`。
    pub symbol: String,
    /// 仓位方向。
    pub side: BinancePositionSide,
    /// 持仓数量（绝对值）。
    pub quantity: Decimal,
    /// 开仓均价。
    pub entry_price: Decimal,
    /// 标记价格。
    pub mark_price: Decimal,
    /// 名义价值（绝对值）。
    pub notional: Decimal,
    /// 未实现盈亏。
    pub unrealized_pnl: Decimal,
    /// 杠杆倍数。
    pub leverage: u32,
    /// 强平价格；无强平价时为 0。
    pub liquidation_price: Decimal,
    /// 数据生成时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}
