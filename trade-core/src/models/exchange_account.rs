//! 交易所子账户概览模型。
//!
//! 客户端提交子账户 API 凭证后，由服务端请求交易所私有接口并返回手续费率
//! 与账户收益数据。凭证只在本次请求内使用，不写入日志。

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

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

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 查询交易所子账户手续费率与收益数据的请求体。
pub struct ExchangeAccountOverviewRequest {
    /// 交易所类型。
    pub exchange: ExchangeAccountProvider,
    /// 币安账户类型；缺省时自动探测（合约有余额用合约，否则用现货）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_kind: Option<ExchangeAccountKind>,
    /// API Key，仅用于本次请求签名。
    pub api_key: String,
    /// API Secret，仅用于本次请求签名。
    pub api_secret: String,
    /// OKX API Passphrase；币安可省略。
    #[serde(default)]
    pub passphrase: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 交易所子账户手续费率与收益概览。
pub struct ExchangeAccountOverview {
    /// 交易所标识。
    pub exchange: String,
    /// 实际查询的账户类型；OKX 统一账户或无法区分时为空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_kind: Option<ExchangeAccountKind>,
    /// Maker 手续费率（小数形式，例如 0.0002 表示 0.02%）。
    pub maker_fee_rate: Decimal,
    /// Taker 手续费率（小数形式，例如 0.0005 表示 0.05%）。
    pub taker_fee_rate: Decimal,
    /// 账户总权益。
    pub total_equity: Decimal,
    /// 可用余额。
    pub available_balance: Decimal,
    /// 未实现盈亏。
    pub unrealized_pnl: Decimal,
    /// 数据生成时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 交易所请求代理配置。
pub struct ExchangeProxySetting {
    /// 是否启用代理；关闭时所有交易所请求均直连，不走任何代理。
    pub enabled: bool,
    /// 代理地址，例如 `http://127.0.0.1:7897`。
    pub proxy_url: String,
    /// 最近更新时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 更新交易所请求代理配置的请求体。
pub struct UpdateExchangeProxySettingRequest {
    /// 是否启用代理。
    pub enabled: bool,
    /// 代理地址，必须以 `http://` 或 `https://` 开头。
    pub proxy_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 交易所请求出口 IP 信息。
pub struct ExchangeEgressIp {
    /// 当前服务端访问交易所时使用的出口 IP。
    pub ip: String,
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

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 查询交易所子账户收益波动历史的请求体。
pub struct ExchangeProfitHistoryRequest {
    /// 本地账户 ID；提供后服务端会按账户缓存打点数据。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Uuid>,
    /// 交易所类型。
    pub exchange: ExchangeAccountProvider,
    /// 币安账户类型；缺省时自动探测（合约有收益流水用合约，否则用现货）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_kind: Option<ExchangeAccountKind>,
    /// API Key，仅用于本次请求签名。
    pub api_key: String,
    /// API Secret，仅用于本次请求签名。
    pub api_secret: String,
    /// OKX API Passphrase；币安可省略。
    #[serde(default)]
    pub passphrase: String,
    /// 查询时间范围。
    pub range: ExchangeProfitRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 收益曲线上的单个时间点（累计净收益）。
pub struct ExchangeProfitPoint {
    /// 时间桶开始时间，统一使用 UTC。
    pub timestamp: DateTime<Utc>,
    /// 从查询区间开始累计到该时间点的净收益。
    pub profit: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 交易所子账户收益波动历史。
pub struct ExchangeProfitHistory {
    /// 交易所标识。
    pub exchange: String,
    /// 查询时间范围。
    pub range: ExchangeProfitRange,
    /// 按时间顺序排列的累计净收益曲线。
    pub points: Vec<ExchangeProfitPoint>,
    /// 区间总净收益。
    pub total_profit: Decimal,
    /// 数据生成时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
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
