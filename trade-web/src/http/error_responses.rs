//! 可复用的 OpenAPI 错误响应声明。
//!
//! 每个类型都实现了 [`utoipa::IntoResponses`]，可以直接写在 handler 的
//! `#[utoipa::path(responses(...))]` 里。这样 `ErrorBody` 的引用和本地化前的中文
//! 说明只在定义处出现一次，避免各 handler 重复书写导致描述漂移。
//!
//! 约定：类型的文档注释就是 OpenAPI 里的 `description`，因此每个类型只能有
//! 一行文档注释，且文案必须与 [`crate::error`] 中的错误类别一致。

// 载荷字段只在派生的 `IntoResponses` 实现里被引用，运行时不会构造这些类型。
#![allow(dead_code)]

use utoipa::IntoResponses;

use crate::http::error::ErrorBody;

/// 认证失败
#[derive(IntoResponses)]
#[response(status = 401)]
pub(crate) struct AuthFailed(ErrorBody);

/// 邮箱或密码错误
#[derive(IntoResponses)]
#[response(status = 401)]
pub(crate) struct InvalidCredentials(ErrorBody);

/// 服务 Token 无用户身份
#[derive(IntoResponses)]
#[response(status = 403)]
pub(crate) struct ServiceTokenHasNoUser(ErrorBody);

/// 用户不存在
#[derive(IntoResponses)]
#[response(status = 404)]
pub(crate) struct UserNotFound(ErrorBody);

/// 所属用户不存在
#[derive(IntoResponses)]
#[response(status = 404)]
pub(crate) struct OwnerNotFound(ErrorBody);

/// 行情报价不存在
#[derive(IntoResponses)]
#[response(status = 404)]
pub(crate) struct MarketQuoteNotFound(ErrorBody);

/// 持仓不存在
#[derive(IntoResponses)]
#[response(status = 404)]
pub(crate) struct PositionNotFound(ErrorBody);

/// 委托单不存在
#[derive(IntoResponses)]
#[response(status = 404)]
pub(crate) struct OrderNotFound(ErrorBody);

/// 策略配置不存在
#[derive(IntoResponses)]
#[response(status = 404)]
pub(crate) struct StrategyNotFound(ErrorBody);

/// 策略模板不存在
#[derive(IntoResponses)]
#[response(status = 404)]
pub(crate) struct StrategyTemplateNotFound(ErrorBody);

/// 回测记录不存在
#[derive(IntoResponses)]
#[response(status = 404)]
pub(crate) struct BacktestNotFound(ErrorBody);

/// 邮箱已存在
#[derive(IntoResponses)]
#[response(status = 409)]
pub(crate) struct EmailExists(ErrorBody);

/// 交易代码已存在
#[derive(IntoResponses)]
#[response(status = 409)]
pub(crate) struct SymbolExists(ErrorBody);

/// 持仓已存在
#[derive(IntoResponses)]
#[response(status = 409)]
pub(crate) struct PositionExists(ErrorBody);

/// 策略名称已存在
#[derive(IntoResponses)]
#[response(status = 409)]
pub(crate) struct StrategyNameExists(ErrorBody);

/// 策略模板名称已存在
#[derive(IntoResponses)]
#[response(status = 409)]
pub(crate) struct StrategyTemplateNameExists(ErrorBody);

/// 请求字段无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidRequestBody(ErrorBody);

/// 查询参数无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidQueryParams(ErrorBody);

/// 用户 ID 格式无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidUserId(ErrorBody);

/// 行情报价 ID 格式无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidMarketQuoteId(ErrorBody);

/// 持仓 ID 格式无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidPositionId(ErrorBody);

/// 委托单 ID 格式无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidOrderId(ErrorBody);

/// 策略 ID 格式无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidStrategyId(ErrorBody);

/// 策略模板 ID 格式无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidStrategyTemplateId(ErrorBody);

/// 回测记录 ID 格式无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidBacktestId(ErrorBody);

/// 状态变更无效
#[derive(IntoResponses)]
#[response(status = 422)]
pub(crate) struct InvalidStatusTransition(ErrorBody);

/// 行情源暂时不可用
#[derive(IntoResponses)]
#[response(status = 502)]
pub(crate) struct ExchangeUnavailable(ErrorBody);

/// 服务器内部错误
#[derive(IntoResponses)]
#[response(status = 500)]
pub(crate) struct InternalFailure(ErrorBody);
