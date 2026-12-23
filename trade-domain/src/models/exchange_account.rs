//! 交易所账户领域枚举与内部收益事件模型。

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
/// 支持的交易所子账户类型。
pub enum ExchangeAccountProvider {
    /// 币安。
    Binance,
    /// OKX。
    Okx,
}

impl ExchangeAccountProvider {
    /// 返回交易所小写标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Binance => "binance",
            Self::Okx => "okx",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
/// 币安账户类型；OKX 统一账户忽略该字段。
pub enum ExchangeAccountKind {
    /// 现货账户。
    #[default]
    Spot,
    /// USDⓈ-M 合约账户。
    Futures,
}

impl ExchangeAccountKind {
    /// 返回账户类型小写标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Spot => "spot",
            Self::Futures => "futures",
        }
    }

    /// 返回中文展示名称。
    pub const fn label(self) -> &'static str {
        match self {
            Self::Spot => "现货",
            Self::Futures => "合约",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
/// 收益波动查询时间范围。
pub enum ExchangeProfitRange {
    /// 最近一天。
    Day,
    /// 最近一周。
    Week,
    /// 最近一月。
    Month,
    /// 最近半年。
    HalfYear,
    /// 最近一年。
    Year,
}

impl ExchangeProfitRange {
    /// 返回收益范围的小写标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::HalfYear => "half_year",
            Self::Year => "year",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// 按账户落地的单笔收益事件（内部使用）。
pub struct ExchangeProfitEvent {
    /// 交易所流水唯一标识，用于去重。
    pub source_key: String,
    /// 事件发生时间。
    pub timestamp: DateTime<Utc>,
    /// 净收益金额。
    pub amount: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// 按日聚合的账户收益打点（内部使用）。
pub struct ExchangeProfitDailyPoint {
    /// UTC 日期。
    pub date: NaiveDate,
    /// 当日净收益。
    pub profit: Decimal,
}
