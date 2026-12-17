//! 交易委托单实体、请求 DTO、响应 DTO 和分页模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
/// 委托方向。
pub enum OrderSide {
    /// 买入。
    Buy,
    /// 卖出。
    Sell,
}

impl OrderSide {
    /// 返回数据库和查询参数使用的稳定小写字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        }
    }

    /// 将数据库存储的小写字符串解析为方向枚举。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "buy" => Some(Self::Buy),
            "sell" => Some(Self::Sell),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
/// 委托状态。
pub enum OrderStatus {
    /// 待成交，可修改为成交或已撤单。
    Pending,
    /// 已成交，终态。
    Filled,
    /// 已撤单，终态。
    Cancelled,
}

impl OrderStatus {
    /// 返回数据库和查询参数使用的稳定小写字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Filled => "filled",
            Self::Cancelled => "cancelled",
        }
    }

    /// 将数据库存储的小写字符串解析为状态枚举。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "filled" => Some(Self::Filled),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, ToSchema)]
/// 委托单数据库实体。
pub struct Order {
    /// 委托单唯一标识，由服务端生成。
    pub id: Uuid,
    /// 所属用户 ID。
    pub user_id: Uuid,
    /// 规范化后的交易代码。
    pub symbol: String,
    /// 买卖方向。
    pub side: OrderSide,
    /// 委托数量。
    pub quantity: i64,
    /// 委托价格。
    pub price: Decimal,
    /// 当前状态。
    pub status: OrderStatus,
    /// 创建时间，统一使用 UTC。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 创建委托单接口的请求体。
pub struct CreateOrderRequest {
    /// 所属用户 ID。
    pub user_id: Uuid,
    /// 原始交易代码；进入业务层后会去除空白并转换为大写。
    pub symbol: String,
    /// 买卖方向。
    pub side: OrderSide,
    /// 委托数量。
    pub quantity: i64,
    /// 委托价格。
    pub price: Decimal,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 更新委托状态接口的请求体。
pub struct UpdateOrderRequest {
    /// 目标状态；仅待成交委托可以变更为成交或已撤单。
    pub status: OrderStatus,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 返回给 API 调用方的委托单数据。
pub struct OrderResponse {
    /// 委托单唯一标识。
    pub id: Uuid,
    /// 所属用户 ID。
    pub user_id: Uuid,
    /// 规范化后的交易代码。
    pub symbol: String,
    /// 买卖方向。
    pub side: OrderSide,
    /// 委托数量。
    pub quantity: i64,
    /// 委托价格。
    pub price: Decimal,
    /// 当前状态。
    pub status: OrderStatus,
    /// 创建时间。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间。
    pub updated_at: DateTime<Utc>,
}

impl From<&Order> for OrderResponse {
    fn from(order: &Order) -> Self {
        Self {
            id: order.id,
            user_id: order.user_id,
            symbol: order.symbol.clone(),
            side: order.side,
            quantity: order.quantity,
            price: order.price,
            status: order.status,
            created_at: order.created_at,
            updated_at: order.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
/// 委托单分页响应。
pub struct OrderPage {
    /// 当前页中的委托单。
    pub items: Vec<OrderResponse>,
    /// 当前页码，从 1 开始。
    pub page: u32,
    /// 当前页大小。
    pub page_size: u32,
    /// 未删除委托单总数。
    pub total: i64,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
/// 委托单列表查询参数。
pub struct ListOrdersQuery {
    /// 页码，默认值为 1。
    #[param(minimum = 1)]
    pub page: u32,
    /// 每页数量，默认值为 20，最大值为 100。
    #[param(minimum = 1, maximum = 100)]
    pub page_size: u32,
    /// 可选用户 ID 过滤条件。
    pub user_id: Option<Uuid>,
    /// 可选状态过滤条件。
    pub status: Option<OrderStatus>,
}

impl Default for ListOrdersQuery {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 20,
            user_id: None,
            status: None,
        }
    }
}
