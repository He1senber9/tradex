//! 交易所子账户查询、代理配置与收益历史 DTO 模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use trade_domain::models::exchange_account::{
    ExchangeAccountKind, ExchangeAccountProvider, ExchangeProfitRange,
};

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
