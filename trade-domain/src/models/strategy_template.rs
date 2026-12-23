//! 策略模板数据库实体模型。

use chrono::{DateTime, Utc};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, ToSchema)]
/// 策略模板数据库实体。
pub struct StrategyTemplate {
    /// 模板唯一标识，由服务端生成。
    pub id: Uuid,
    /// 模板名称，活跃模板中唯一。
    pub name: String,
    /// 适用策略类型，例如 `MA_CROSS`、`GRID`。
    pub strategy_type: String,
    /// 默认策略参数 JSON 对象。
    pub default_parameters: Value,
    /// 创建时间，统一使用 UTC。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}
