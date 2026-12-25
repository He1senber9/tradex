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
    /// 15 分钟 K 线。
    #[serde(rename = "15m")]
    FifteenMinutes,
    /// 1 小时 K 线。
    #[serde(rename = "1h")]
    OneHour,
    /// 4 小时 K 线。
    #[serde(rename = "4h")]
    FourHours,
    /// 1 日 K 线（用于行情展示与回测）。
    #[serde(rename = "1d")]
    OneDay,
}

impl KlineInterval {
    /// 返回交易所接口使用的周期标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OneMinute => "1m",
            Self::FiveMinutes => "5m",
            Self::FifteenMinutes => "15m",
            Self::OneHour => "1h",
            Self::FourHours => "4h",
            Self::OneDay => "1d",
        }
    }

    /// 返回中文展示名称。
    pub const fn label(self) -> &'static str {
        match self {
            Self::OneMinute => "1 分钟",
            Self::FiveMinutes => "5 分钟",
            Self::FifteenMinutes => "15 分钟",
            Self::OneHour => "1 小时",
            Self::FourHours => "4 小时",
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
            "15m" => Ok(Self::FifteenMinutes),
            "1h" => Ok(Self::OneHour),
            "4h" => Ok(Self::FourHours),
            "1d" => Ok(Self::OneDay),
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

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::KlineInterval;

    const ALL: [(KlineInterval, &str, &str); 6] = [
        (KlineInterval::OneMinute, "1m", "1 分钟"),
        (KlineInterval::FiveMinutes, "5m", "5 分钟"),
        (KlineInterval::FifteenMinutes, "15m", "15 分钟"),
        (KlineInterval::OneHour, "1h", "1 小时"),
        (KlineInterval::FourHours, "4h", "4 小时"),
        (KlineInterval::OneDay, "1d", "1 日"),
    ];

    #[test]
    fn interval_strings_labels_and_parsing_cover_all_periods() {
        for (interval, raw, label) in ALL {
            assert_eq!(interval.as_str(), raw);
            assert_eq!(interval.to_string(), raw);
            assert_eq!(format!("{interval}"), raw);
            assert_eq!(interval.label(), label);
            assert_eq!(KlineInterval::from_str(raw), Ok(interval));
            assert_eq!(
                KlineInterval::from_str(&raw.to_ascii_uppercase()),
                Ok(interval)
            );
            assert_eq!(KlineInterval::from_str(&format!(" {raw} ")), Ok(interval));
        }
    }

    #[test]
    fn interval_serde_round_trips_lowercase_codes() {
        for (interval, raw, _) in ALL {
            let serialized = serde_json::to_string(&interval).expect("serialize interval");
            assert_eq!(serialized, format!("\"{raw}\""));
            let parsed: KlineInterval =
                serde_json::from_str(&serialized).expect("deserialize interval");
            assert_eq!(parsed, interval);
        }
    }

    #[test]
    fn interval_rejects_unknown_or_legacy_values() {
        for raw in ["", "  ", "3m", "30m", "2h", "1w", "day"] {
            assert_eq!(KlineInterval::from_str(raw), Err(()));
        }
        assert!(serde_json::from_str::<KlineInterval>("\"2h\"").is_err());
    }
}
