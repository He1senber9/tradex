//! 委托单实体与领域枚举模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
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
