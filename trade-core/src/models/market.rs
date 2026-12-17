//! 行情报价实体、请求 DTO、响应 DTO 和分页模型。
//!
//! 报价金额和涨跌幅使用 `Decimal`，避免浮点误差，并在 JSON 中以字符串传输。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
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

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 创建行情报价接口的请求体。
pub struct CreateMarketQuoteRequest {
    /// 原始交易代码；进入业务层后会去除空白并转换为大写。
    pub symbol: String,
    /// 原始展示名称。
    pub name: String,
    /// 最新价格。
    pub price: Decimal,
    /// 涨跌幅百分比。
    pub change_percent: Decimal,
}

#[derive(Debug, Default, Deserialize, Serialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
/// 局部更新行情报价接口的请求体。
pub struct UpdateMarketQuoteRequest {
    /// 新展示名称；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 新价格；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<Decimal>,
    /// 新涨跌幅百分比；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_percent: Option<Decimal>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 返回给 API 调用方的行情报价数据。
pub struct MarketQuoteResponse {
    /// 报价唯一标识。
    pub id: Uuid,
    /// 规范化后的交易代码。
    pub symbol: String,
    /// 展示名称。
    pub name: String,
    /// 最新价格。
    pub price: Decimal,
    /// 涨跌幅百分比。
    pub change_percent: Decimal,
    /// 创建时间。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间。
    pub updated_at: DateTime<Utc>,
}

impl From<&MarketQuote> for MarketQuoteResponse {
    fn from(quote: &MarketQuote) -> Self {
        Self {
            id: quote.id,
            symbol: quote.symbol.clone(),
            name: quote.name.clone(),
            price: quote.price,
            change_percent: quote.change_percent,
            created_at: quote.created_at,
            updated_at: quote.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
/// 行情报价分页响应。
pub struct MarketQuotePage {
    /// 当前页中的报价。
    pub items: Vec<MarketQuoteResponse>,
    /// 当前页码，从 1 开始。
    pub page: u32,
    /// 当前页大小。
    pub page_size: u32,
    /// 报价总数。
    pub total: i64,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
/// 行情报价列表查询参数。
pub struct ListMarketQuotesQuery {
    /// 页码，默认值为 1。
    #[param(minimum = 1)]
    pub page: u32,
    /// 每页数量，默认值为 20，最大值为 100。
    #[param(minimum = 1, maximum = 100)]
    pub page_size: u32,
}

impl Default for ListMarketQuotesQuery {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 20,
        }
    }
}
