//! 币安账户仓位查询请求与响应模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use trade_domain::models::binance::BinancePosition;

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 币安账户仓位查询请求体。
pub struct BinanceAccountPositionsRequest {
    /// 币安 API Key，仅用于本次请求签名。
    pub api_key: String,
    /// 币安 API Secret，仅用于本次请求签名。
    pub api_secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 币安合约账户当前仓位列表。
pub struct BinancePositionList {
    /// 交易所标识，当前固定为 `binance`。
    pub exchange: String,
    /// 非零仓位列表，按交易对字母序排列。
    pub positions: Vec<BinancePosition>,
    /// 所有仓位名义价值绝对值之和。
    pub total_notional: Decimal,
    /// 所有仓位未实现盈亏之和。
    pub total_unrealized_pnl: Decimal,
    /// 数据生成时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}
