//! 策略回测 HTTP handler。

use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};

use crate::{
    http::{
        error::{HttpError, from_json_rejection},
        error_responses::{AuthFailed, InternalFailure, InvalidRequestBody},
    },
    i18n::Locale,
    state::AppState,
};
use trade_contract::models::backtest::{BacktestResponse, CreateBacktestRequest};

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
