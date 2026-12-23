//! 策略配置数据库实体模型。

use chrono::{DateTime, Utc};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, ToSchema)]
/// 策略配置数据库实体。
pub struct Strategy {
    /// 策略唯一标识，由服务端生成。
    pub id: Uuid,
    /// 策略名称，活跃策略中唯一。
    pub name: String,
    /// 策略类型，例如 `MA_CROSS`、`GRID`、`MACD`。
    pub strategy_type: String,
    /// 策略交易对，例如 `BTC/USDT`。
    pub symbol: String,
    /// 策略参数 JSON 对象。
    pub parameters: Value,
    /// 创建时间，统一使用 UTC。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间，统一使用 UTC。
    pub updated_at: DateTime<Utc>,
}
