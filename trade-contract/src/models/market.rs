//! 行情报价与公开行情请求、响应模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use trade_domain::models::market::{ExchangeKline, ExchangeMarket, KlineInterval, MarketQuote};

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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 外部交易所的实时行情快照。
///
/// 由服务端代理外部行情源生成，不写入本地报价表；金额字段与
/// [`MarketQuoteResponse`] 一致，最多保留 4 位小数。
pub struct ExchangeTicker {
    /// 交易所标识，当前固定为 `binance`。
    pub exchange: String,
    /// 规范化后的交易代码，例如 `BTC-USDT`。
    pub symbol: String,
    /// 最新成交价。
    pub price: Decimal,
    /// 24 小时涨跌幅百分比。
    pub change_percent: Decimal,
    /// 行情快照时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
/// 交易所实时行情查询参数。
pub struct ExchangeTickerQuery {
    /// 交易所，缺省为 `binance`。
    #[serde(default)]
    pub exchange: ExchangeMarket,
    /// 交易代码，缺省为 `BTC-USDT`；支持 `BTC-USDT` 与 `BTCUSDT` 两种写法。
    pub symbol: String,
}

impl Default for ExchangeTickerQuery {
    fn default() -> Self {
        Self {
            exchange: ExchangeMarket::Binance,
            symbol: "BTC-USDT".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
/// 外部交易所的 K 线序列。
pub struct ExchangeKlineSeries {
    /// 交易所标识，当前固定为 `binance`。
    pub exchange: String,
    /// 规范化后的交易代码，例如 `BTC-USDT`。
    pub symbol: String,
    /// K 线周期。
    pub interval: KlineInterval,
    /// 按开盘时间升序排列的 K 线。
    pub items: Vec<ExchangeKline>,
    /// 序列生成时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
/// 交易所 K 线查询参数。
pub struct ExchangeKlineQuery {
    /// 交易所，缺省为 `binance`。
    #[serde(default)]
    pub exchange: ExchangeMarket,
    /// 交易代码，缺省为 `BTC-USDT`；支持 `BTC-USDT` 与 `BTCUSDT` 两种写法。
    pub symbol: String,
    /// K 线周期，支持 `1m`、`5m`、`15m`、`1h`、`4h`、`1d`，缺省为 `1m`。
    pub interval: KlineInterval,
    /// 返回的 K 线数量，范围 `1..=1000`，缺省为 100。
    pub limit: u32,
}

impl Default for ExchangeKlineQuery {
    fn default() -> Self {
        Self {
            exchange: ExchangeMarket::Binance,
            symbol: "BTC-USDT".to_owned(),
            interval: KlineInterval::default(),
            limit: 100,
        }
    }
}

/// 盘口单档报价。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
pub struct ExchangeOrderBookLevel {
    /// 委托价格，最多保留 4 位小数。
    pub price: Decimal,
    /// 委托数量，最多保留 8 位小数。
    pub quantity: Decimal,
}

/// 外部交易所盘口快照。
///
/// 买单与卖单均按价格优先排序：买单价格由高到低，卖单价格由低到高。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
pub struct ExchangeOrderBook {
    /// 交易所标识，当前固定为 `binance`。
    pub exchange: String,
    /// 规范化后的交易代码，例如 `BTC-USDT`。
    pub symbol: String,
    /// 交易所返回的最新更新序号。
    pub last_update_id: i64,
    /// 买盘档位，价格由高到低。
    pub bids: Vec<ExchangeOrderBookLevel>,
    /// 卖盘档位，价格由低到高。
    pub asks: Vec<ExchangeOrderBookLevel>,
    /// 快照生成时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
/// 交易所盘口查询参数。
pub struct ExchangeOrderBookQuery {
    /// 交易所，缺省为 `binance`。
    #[serde(default)]
    pub exchange: ExchangeMarket,
    /// 交易代码，缺省为 `BTC-USDT`；支持 `BTC-USDT` 与 `BTCUSDT` 两种写法。
    pub symbol: String,
    /// 单边档位数量，仅支持 `5`、`10`、`20`、`50`、`100`、`500`、`1000`、`5000`，缺省为 20。
    pub limit: u32,
}

impl Default for ExchangeOrderBookQuery {
    fn default() -> Self {
        Self {
            exchange: ExchangeMarket::Binance,
            symbol: "BTC-USDT".to_owned(),
            limit: 20,
        }
    }
}

/// 单个交易所的网络延迟探测结果。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
pub struct ExchangeLatency {
    /// 交易所标识，例如 `binance`、`okx`。
    pub exchange: String,
    /// 交易所展示名称。
    pub name: String,
    /// 是否成功连通。
    pub reachable: bool,
    /// 最近一次成功响应的往返延迟（毫秒）；不可达时为 `None`。
    pub latency_ms: Option<u64>,
    /// 探测时间，统一使用 UTC。
    pub checked_at: DateTime<Utc>,
}

/// 各交易所网络延迟探测结果列表。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
pub struct ExchangeLatencyList {
    /// 各交易所探测结果。
    pub items: Vec<ExchangeLatency>,
    /// 列表生成时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}
