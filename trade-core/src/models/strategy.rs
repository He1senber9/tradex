//! 策略配置实体、请求 DTO、响应 DTO 和分页模型。
//!
//! 策略主信息（含策略类型与交易对）存储在策略主表，实际参数由仓储拆分到
//! 以 `strategy_id` 关联的竖向参数表；API 仍以 JSON 对象交换参数。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};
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

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 创建策略配置接口的请求体。
pub struct CreateStrategyRequest {
    /// 策略名称。
    pub name: String,
    /// 策略类型。
    pub strategy_type: String,
    /// 策略交易对，例如 `BTC/USDT`。
    pub symbol: String,
    /// 策略参数 JSON 对象。
    pub parameters: Value,
}

#[derive(Debug, Default, Deserialize, Serialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
/// 局部更新策略配置接口的请求体。
pub struct UpdateStrategyRequest {
    /// 新策略名称；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 新策略类型；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy_type: Option<String>,
    /// 新策略交易对；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// 新策略参数 JSON 对象；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 返回给 API 调用方的策略配置数据。
pub struct StrategyResponse {
    /// 策略唯一标识。
    pub id: Uuid,
    /// 策略名称。
    pub name: String,
    /// 策略类型。
    pub strategy_type: String,
    /// 策略交易对。
    pub symbol: String,
    /// 策略参数 JSON 对象。
    pub parameters: Value,
    /// 创建时间。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间。
    pub updated_at: DateTime<Utc>,
}

impl From<&Strategy> for StrategyResponse {
    fn from(strategy: &Strategy) -> Self {
        Self {
            id: strategy.id,
            name: strategy.name.clone(),
            strategy_type: strategy.strategy_type.clone(),
            symbol: strategy.symbol.clone(),
            parameters: strategy.parameters.clone(),
            created_at: strategy.created_at,
            updated_at: strategy.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
/// 策略配置分页响应。
pub struct StrategyPage {
    /// 当前页中的策略配置。
    pub items: Vec<StrategyResponse>,
    /// 当前页码，从 1 开始。
    pub page: u32,
    /// 当前页大小。
    pub page_size: u32,
    /// 未删除策略配置总数。
    pub total: i64,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
/// 策略配置列表查询参数。
pub struct ListStrategiesQuery {
    /// 页码，默认值为 1。
    #[param(minimum = 1)]
    pub page: u32,
    /// 每页数量，默认值为 20，最大值为 100。
    #[param(minimum = 1, maximum = 100)]
    pub page_size: u32,
}

impl Default for ListStrategiesQuery {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 20,
        }
    }
}
