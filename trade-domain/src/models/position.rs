//! 持仓数据库实体模型。

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use utoipa::ToSchema;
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
