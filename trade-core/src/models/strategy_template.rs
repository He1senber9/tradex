//! 策略模板配置实体、请求 DTO、响应 DTO 和分页模型。
//!
//! 模板用于预置策略类型与默认参数，便于新建策略配置时复用。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};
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

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
/// 创建策略模板接口的请求体。
pub struct CreateStrategyTemplateRequest {
    /// 模板名称。
    pub name: String,
    /// 适用策略类型。
    pub strategy_type: String,
    /// 默认策略参数 JSON 对象。
    pub default_parameters: Value,
}

#[derive(Debug, Default, Deserialize, Serialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
/// 局部更新策略模板接口的请求体。
pub struct UpdateStrategyTemplateRequest {
    /// 新模板名称；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 新适用策略类型；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy_type: Option<String>,
    /// 新默认参数 JSON 对象；`None` 表示不修改。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_parameters: Option<Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
/// 返回给 API 调用方的策略模板数据。
pub struct StrategyTemplateResponse {
    /// 模板唯一标识。
    pub id: Uuid,
    /// 模板名称。
    pub name: String,
    /// 适用策略类型。
    pub strategy_type: String,
    /// 默认策略参数 JSON 对象。
    pub default_parameters: Value,
    /// 创建时间。
    pub created_at: DateTime<Utc>,
    /// 最近更新时间。
    pub updated_at: DateTime<Utc>,
}

impl From<&StrategyTemplate> for StrategyTemplateResponse {
    fn from(template: &StrategyTemplate) -> Self {
        Self {
            id: template.id,
            name: template.name.clone(),
            strategy_type: template.strategy_type.clone(),
            default_parameters: template.default_parameters.clone(),
            created_at: template.created_at,
            updated_at: template.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
/// 策略模板分页响应。
pub struct StrategyTemplatePage {
    /// 当前页中的策略模板。
    pub items: Vec<StrategyTemplateResponse>,
    /// 当前页码，从 1 开始。
    pub page: u32,
    /// 当前页大小。
    pub page_size: u32,
    /// 未删除策略模板总数。
    pub total: i64,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
/// 策略模板列表查询参数。
pub struct ListStrategyTemplatesQuery {
    /// 页码，默认值为 1。
    #[param(minimum = 1)]
    pub page: u32,
    /// 每页数量，默认值为 20，最大值为 100。
    #[param(minimum = 1, maximum = 100)]
    pub page_size: u32,
}

impl Default for ListStrategyTemplatesQuery {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 20,
        }
    }
}
