//! 持仓实体、请求 DTO、响应 DTO 和分页模型。
//!
//! 持仓通过 `user_id` 关联用户，但数据库不建立外键，关联完整性由应用事务和
//! 业务校验维护。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, ToSchema)]
/// 持仓数据库实体。
pub struct Position {
    /// 持仓唯一标识，由服务端生成。
    pub id: Uuid,
    /// 所属用户 ID。
    pub user_id: Uuid,
    /// 规范化后的交易代码。
    pub symbol: String,
    /// 持仓数量，必须为正整数。
    pub quantity: i64,
    /// 平均成本价，非负，最多保留 4 位小数。
    pub avg_cost: Decimal,
    /// 创建时间，统一使用 UTC。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 创建持仓接口的请求体。
pub struct CreatePositionRequest {
    /// 所属用户 ID。
    pub user_id: Uuid,
    /// 原始交易代码；进入业务层后会去除空白并转换为大写。
    pub symbol: String,
    /// 持仓数量。
    pub quantity: i64,
    /// 平均成本价。
    pub avg_cost: Decimal,
}

#[derive(Debug, Default, Deserialize, Serialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
/// 局部更新持仓接口的请求体。
pub struct UpdatePositionRequest {
    /// 新持仓数量；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantity: Option<i64>,
    /// 新平均成本价；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_cost: Option<Decimal>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 返回给 API 调用方的持仓数据。
///
/// 当存在同交易代码的行情报价时，响应会附带当前价、市值和浮动盈亏；否则这些
/// 字段为空。
pub struct PositionResponse {
    /// 持仓唯一标识。
    pub id: Uuid,
    /// 所属用户 ID。
    pub user_id: Uuid,
    /// 规范化后的交易代码。
    pub symbol: String,
    /// 持仓数量。
    pub quantity: i64,
    /// 平均成本价。
    pub avg_cost: Decimal,
    /// 当前行情价；无对应行情时为 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub market_price: Option<Decimal>,
    /// 按当前行情价计算的市值；无对应行情时为 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub market_value: Option<Decimal>,
    /// 浮动盈亏；无对应行情时为 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unrealized_pnl: Option<Decimal>,
    /// 创建时间。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间。
    pub updated_at: DateTime<Utc>,
}

impl PositionResponse {
    /// 根据持仓实体和可选行情报价构造响应。
    pub fn from_position(position: &Position, market_price: Option<Decimal>) -> Self {
        let quantity = Decimal::from(position.quantity);
        let market_value = market_price.map(|price| price * quantity);
        let unrealized_pnl = market_price.map(|price| (price - position.avg_cost) * quantity);

        Self {
            id: position.id,
            user_id: position.user_id,
            symbol: position.symbol.clone(),
            quantity: position.quantity,
            avg_cost: position.avg_cost,
            market_price,
            market_value,
            unrealized_pnl,
            created_at: position.created_at,
            updated_at: position.updated_at,
        }
    }
}

impl From<&Position> for PositionResponse {
    fn from(position: &Position) -> Self {
        Self::from_position(position, None)
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
/// 持仓分页响应。
pub struct PositionPage {
    /// 当前页中的持仓。
    pub items: Vec<PositionResponse>,
    /// 当前页码，从 1 开始。
    pub page: u32,
    /// 当前页大小。
    pub page_size: u32,
    /// 未删除持仓总数。
    pub total: i64,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
/// 持仓列表查询参数。
pub struct ListPositionsQuery {
    /// 页码，默认值为 1。
    #[param(minimum = 1)]
    pub page: u32,
    /// 每页数量，默认值为 20，最大值为 100。
    #[param(minimum = 1, maximum = 100)]
    pub page_size: u32,
    /// 可选用户 ID 过滤条件。
    pub user_id: Option<Uuid>,
}

impl Default for ListPositionsQuery {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 20,
            user_id: None,
        }
    }
}
