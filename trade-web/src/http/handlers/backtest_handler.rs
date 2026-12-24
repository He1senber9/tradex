//! 策略回测 HTTP handler。

use axum::{
    Json,
    extract::{
        Extension, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
};
use uuid::Uuid;

use crate::{
    error::{AppError, ValidationIssue},
    http::{
        error::{HttpError, from_json_rejection, from_query_rejection},
        error_responses::{
            AuthFailed, BacktestNotFound, InternalFailure, InvalidBacktestId, InvalidQueryParams,
            InvalidRequestBody,
        },
    },
    i18n::Locale,
    state::AppState,
};
use trade_contract::models::backtest::{
    BacktestPage, BacktestResponse, CreateBacktestRequest, ListBacktestsQuery,
};

/// 处理 `GET /api/v1/backtests`。
///
/// # Errors
///
/// 查询参数非法或回测历史查询失败时返回 HTTP 错误。
#[utoipa::path(
    get,
    path = "/backtests",
    operation_id = "list_backtests",
    tag = "backtests",
    security(("bearer_auth" = [])),
    params(ListBacktestsQuery),
    responses(
        (status = 200, description = "回测历史分页列表", body = BacktestPage),
        AuthFailed,
        InvalidQueryParams,
        InternalFailure
    )
)]
pub(crate) async fn list_backtests(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    query: Result<Query<ListBacktestsQuery>, QueryRejection>,
) -> Result<Json<BacktestPage>, HttpError> {
    let Query(query) = query.map_err(|rejection| from_query_rejection(rejection, locale))?;
    state
        .backtest_service
        .list(query)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `POST /api/v1/backtests`。
///
/// # Errors
///
/// 参数非法、策略不存在、行情拉取失败或内部错误时返回 HTTP 错误。
#[utoipa::path(
    post,
    path = "/backtests",
    operation_id = "run_backtest",
    tag = "backtests",
    security(("bearer_auth" = [])),
    request_body = CreateBacktestRequest,
    responses(
        (status = 200, description = "回测执行完成", body = BacktestResponse),
        AuthFailed,
        InvalidRequestBody,
        InternalFailure
    )
)]
pub(crate) async fn run_backtest(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    payload: Result<Json<CreateBacktestRequest>, JsonRejection>,
) -> Result<Json<BacktestResponse>, HttpError> {
    let Json(request) = payload.map_err(|rejection| from_json_rejection(rejection, locale))?;
    state
        .backtest_service
        .run(request)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

/// 处理 `GET /api/v1/backtests/{id}`。
///
/// # Errors
///
/// ID 非法返回 `422`；记录不存在返回 `404`；内部查询失败返回 `500`。
#[utoipa::path(
    get,
    path = "/backtests/{id}",
    operation_id = "get_backtest",
    tag = "backtests",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "回测记录 UUID")),
    responses(
        (status = 200, description = "回测历史详情", body = BacktestResponse),
        AuthFailed,
        BacktestNotFound,
        InvalidBacktestId,
        InternalFailure
    )
)]
pub(crate) async fn get_backtest(
    State(state): State<AppState>,
    Extension(locale): Extension<Locale>,
    Path(raw_id): Path<String>,
) -> Result<Json<BacktestResponse>, HttpError> {
    let id = parse_backtest_id(&raw_id).map_err(|error| HttpError::new(error, locale))?;
    state
        .backtest_service
        .get(id)
        .await
        .map(Json)
        .map_err(|error| HttpError::new(error, locale))
}

fn parse_backtest_id(raw_id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw_id)
        .map_err(|_| AppError::validation("id", ValidationIssue::BacktestIdInvalid))
}
