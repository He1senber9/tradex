//! 行情报价与公开行情领域模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, ToSchema)]
/// 行情报价数据库实体。
pub struct MarketQuote {
    /// 报价唯一标识，由服务端生成。
    pub id: Uuid,
    /// 规范化后的交易代码，例如 `AAPL` 或 `BTC-USDT`。
    pub symbol: String,
    /// 展示名称。
    pub name: String,
    /// 最新价格，非负，最多保留 4 位小数。
    pub price: Decimal,
    /// 涨跌幅百分比，最多保留 4 位小数。
    pub change_percent: Decimal,
    /// 创建时间，统一使用 UTC。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
/// 公开行情交易所。
pub enum ExchangeMarket {
    /// 币安现货。
    #[default]
    Binance,
    /// 币安 U 本位合约。
    #[serde(rename = "binance_futures")]
    BinanceFutures,
    /// OKX 现货 / 美股代币。
    Okx,
}

impl ExchangeMarket {
    /// 返回交易所小写标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Binance => "binance",
            Self::BinanceFutures => "binance_futures",
            Self::Okx => "okx",
        }
    }
}

/// 交易所 K 线周期。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize, Serialize, ToSchema)]
pub enum KlineInterval {
    /// 1 分钟 K 线。
    #[default]
    #[serde(rename = "1m")]
    OneMinute,
    /// 5 分钟 K 线。
    #[serde(rename = "5m")]
    FiveMinutes,
    /// 1 小时 K 线。
    #[serde(rename = "1h")]
    OneHour,
    /// 1 日 K 线（主要用于回测）。
    #[serde(rename = "1d")]
    OneDay,
}

impl KlineInterval {
    /// 返回交易所接口使用的周期标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OneMinute => "1m",
            Self::FiveMinutes => "5m",
            Self::OneHour => "1h",
            Self::OneDay => "1d",
        }
    }

    /// 返回中文展示名称。
    pub const fn label(self) -> &'static str {
        match self {
            Self::OneMinute => "1 分钟",
            Self::FiveMinutes => "5 分钟",
            Self::OneHour => "1 小时",
            Self::OneDay => "1 日",
        }
    }
}

impl std::fmt::Display for KlineInterval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for KlineInterval {
    type Err = ();

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "1m" => Ok(Self::OneMinute),
            "5m" => Ok(Self::FiveMinutes),
            "1h" => Ok(Self::OneHour),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 交易所的单根 K 线。
pub struct ExchangeKline {
    /// K 线开盘时间，统一使用 UTC。
    pub open_time: DateTime<Utc>,
    /// 开盘价。
    pub open: Decimal,
    /// 最高价。
    pub high: Decimal,
    /// 最低价。
    pub low: Decimal,
    /// 收盘价。
    pub close: Decimal,
    /// 成交量。
    pub volume: Decimal,
}
