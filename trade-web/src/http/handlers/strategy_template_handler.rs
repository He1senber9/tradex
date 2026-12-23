//! HTTP 层策略模板资源的 Axum handler。

use axum::{
    Json,
    extract::{
        Extension, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
};
use uuid::Uuid;

use crate::{
    error::{AppError, ValidationIssue},
    http::{
        error::{HttpError, from_json_rejection, from_query_rejection},
        error_responses::{
            AuthFailed, InternalFailure, InvalidQueryParams, InvalidRequestBody,
            InvalidStrategyTemplateId, StrategyTemplateNameExists, StrategyTemplateNotFound,
        },
    },
    i18n::Locale,
    state::AppState,
};
use trade_contract::models::strategy_template::{
    CreateStrategyTemplateRequest, ListStrategyTemplatesQuery, StrategyTemplatePage,
    StrategyTemplateResponse, UpdateStrategyTemplateRequest,
};

/// 处理 `GET /api/v1/strategy-templates`。
///
/// # Errors
///
/// 查询参数非法或仓储查询失败时返回 HTTP 错误。
#[utoipa::path(
    get,
    path = "/strategy-templates",
    operation_id = "list_strategy_templates",
    tag = "strategy-templates",
    security(("bearer_auth" = [])),
    params(ListStrategyTemplatesQuery),
    responses(
        (status = 200, description = "策略模板分页列表", body = StrategyTemplatePage),
        AuthFailed,
        InvalidQueryParams,
        InternalFailure
    )
)]
pub(crate) async fn list_strategy_templates(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ListStrategyTemplatesQuery>, QueryRejection>,
) -> Result<Json<StrategyTemplatePage>, HttpError> {
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    state
        .strategy_template_service
        .list(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/strategy-templates`。
///
/// # Errors
///
/// 请求体格式、字段校验、名称冲突或数据库操作失败时返回 HTTP 错误。
#[utoipa::path(
    post,
    path = "/strategy-templates",
    operation_id = "create_strategy_template",
    tag = "strategy-templates",
    security(("bearer_auth" = [])),
    request_body = CreateStrategyTemplateRequest,
    responses(
        (status = 201, description = "策略模板创建成功", body = StrategyTemplateResponse),
        AuthFailed,
        StrategyTemplateNameExists,
        InvalidRequestBody,
        InternalFailure
    )
)]
pub(crate) async fn create_strategy_template(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<CreateStrategyTemplateRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<StrategyTemplateResponse>), HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    let strategy = state
        .strategy_template_service
        .create(request)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok((StatusCode::CREATED, Json(strategy)))
}

/// 处理 `GET /api/v1/strategy-templates/{id}`。
///
/// # Errors
///
/// ID 非法返回 `422`；策略不存在返回 `404`。
#[utoipa::path(
    get,
    path = "/strategy-templates/{id}",
    operation_id = "get_strategy_template",
    tag = "strategy-templates",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "策略模板 UUID")),
    responses(
        (status = 200, description = "策略模板详情", body = StrategyTemplateResponse),
        AuthFailed,
        StrategyTemplateNotFound,
        InvalidStrategyTemplateId
    )
)]
pub(crate) async fn get_strategy_template(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<Json<StrategyTemplateResponse>, HttpError> {
    let id = parse_strategy_template_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .strategy_template_service
        .get(id)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `PATCH /api/v1/strategy-templates/{id}`。
///
/// # Errors
///
/// ID 或请求体非法、字段校验失败、策略不存在或名称冲突时返回 HTTP 错误。
#[utoipa::path(
    patch,
    path = "/strategy-templates/{id}",
    operation_id = "update_strategy_template",
    tag = "strategy-templates",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "策略模板 UUID")),
    request_body = UpdateStrategyTemplateRequest,
    responses(
        (status = 200, description = "策略模板更新成功", body = StrategyTemplateResponse),
        AuthFailed,
        StrategyTemplateNotFound,
        StrategyTemplateNameExists,
        InvalidRequestBody
    )
)]
pub(crate) async fn update_strategy_template(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
    payload: Result<Json<UpdateStrategyTemplateRequest>, JsonRejection>,
) -> Result<Json<StrategyTemplateResponse>, HttpError> {
    let id = parse_strategy_template_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .strategy_template_service
        .update(id, request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `DELETE /api/v1/strategy-templates/{id}`。
///
/// # Errors
///
/// ID 非法返回 `422`；策略不存在返回 `404`。
#[utoipa::path(
    delete,
    path = "/strategy-templates/{id}",
    operation_id = "delete_strategy_template",
    tag = "strategy-templates",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "策略模板 UUID")),
    responses(
        (status = 204, description = "策略模板删除成功"),
        AuthFailed,
        StrategyTemplateNotFound,
        InvalidStrategyTemplateId
    )
)]
pub(crate) async fn delete_strategy_template(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<StatusCode, HttpError> {
    let id = parse_strategy_template_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .strategy_template_service
        .delete(id)
        .await
        .map_err(|error| HttpError::new(error, locale))?;
    Ok(StatusCode::NO_CONTENT)
}

fn parse_strategy_template_id(raw_id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw_id)
        .map_err(|_| AppError::validation("id", ValidationIssue::StrategyTemplateIdInvalid))
}
