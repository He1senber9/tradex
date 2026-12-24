//! 传输层无关的应用错误。
//!
//! 业务层和数据层错误统一转换为 [`AppError`]。HTTP 状态码和 JSON 错误体映射
//! 位于各消费端的传输层，使同一套业务错误可被 API 与桌面客户端复用。

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
/// 可翻译的输入校验问题类型。
pub enum ValidationIssue {
    #[error("page must be at least 1")]
    /// 页码小于 1。
    PageTooSmall,

    #[error("page_size must be between {min} and {max}")]
    /// 页大小不在允许范围内。
    PageSizeOutOfRange {
        /// 允许的最小页大小。
        min: u32,
        /// 允许的最大页大小。
        max: u32,
    },

    #[error("pagination parameters are too large")]
    /// 分页偏移量计算溢出。
    PaginationTooLarge,

    #[error("at least one field must be provided")]
    /// 更新请求没有提供任何字段。
    UpdateEmpty,

    #[error("name must not be empty")]
    /// 用户名称为空。
    NameEmpty,

    #[error("name must not exceed {max} characters")]
    /// 用户名超过最大字符数。
    NameTooLong {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("email format is invalid")]
    /// 邮箱格式不符合要求。
    EmailInvalid,

    #[error("password must contain at least {min} characters")]
    /// 密码长度低于安全下限。
    PasswordTooShort {
        /// 允许的最小字符数。
        min: usize,
    },

    #[error("password must not exceed {max} characters")]
    /// 密码长度超过安全上限。
    PasswordTooLong {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("user id must be a valid UUID")]
    /// 用户 ID 无法解析为 UUID。
    UserIdInvalid,

    #[error("market quote id must be a valid UUID")]
    /// 行情报价 ID 无法解析为 UUID。
    MarketQuoteIdInvalid,

    #[error("position id must be a valid UUID")]
    /// 持仓 ID 无法解析为 UUID。
    PositionIdInvalid,

    #[error("order id must be a valid UUID")]
    /// 委托单 ID 无法解析为 UUID。
    OrderIdInvalid,

    #[error("strategy id must be a valid UUID")]
    /// 策略 ID 无法解析为 UUID。
    StrategyIdInvalid,

    #[error("strategy template id must be a valid UUID")]
    /// 策略模板 ID 无法解析为 UUID。
    StrategyTemplateIdInvalid,

    #[error("backtest id must be a valid UUID")]
    /// 回测记录 ID 无法解析为 UUID。
    BacktestIdInvalid,

    #[error("strategy name must be 1 to {max} characters")]
    /// 策略名称长度不合法。
    StrategyNameInvalid {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("strategy type must be 1 to {max} ASCII letters, digits, '_' or '-'")]
    /// 策略类型格式不合法。
    StrategyTypeInvalid {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("strategy parameters must be a JSON object with at most {max} characters")]
    /// 策略参数不是合法 JSON 对象或超过长度限制。
    StrategyParametersInvalid {
        /// 允许的最大序列化字符数。
        max: usize,
    },

    #[error("strategy description must not exceed {max} characters")]
    /// 策略描述超过最大字符数。
    StrategyDescriptionTooLong {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("only pending orders can change status")]
    /// 非待成交委托不允许变更状态。
    OrderNotPending,

    #[error("symbol must not be empty")]
    /// 交易代码为空。
    SymbolEmpty,

    #[error("symbol must not exceed {max} characters")]
    /// 交易代码超过最大字符数。
    SymbolTooLong {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("symbol contains unsupported characters")]
    /// 交易代码包含不允许的字符。
    SymbolInvalid,

    #[error("price must be non-negative and have at most 4 fractional digits")]
    /// 价格格式或范围无效。
    PriceInvalid,

    #[error("change percent must be between -1000 and 1000 with at most 4 fractional digits")]
    /// 涨跌幅超出允许范围或小数位过多。
    ChangePercentInvalid,

    #[error("quantity must be between {min} and {max}")]
    /// 持仓数量不在允许范围内。
    QuantityOutOfRange {
        /// 允许的最小数量。
        min: i64,
        /// 允许的最大数量。
        max: i64,
    },

    #[error("average cost must be non-negative and have at most 4 fractional digits")]
    /// 平均成本价格式或范围无效。
    AvgCostInvalid,

    #[error("kline limit must be between {min} and {max}")]
    /// K 线数量不在允许范围内。
    KlineLimitOutOfRange {
        /// 允许的最小数量。
        min: u32,
        /// 允许的最大数量。
        max: u32,
    },

    #[error("order book limit is not supported")]
    /// 盘口档位不是交易所支持的档位。
    OrderBookLimitInvalid,

    #[error("binance api key must be 1 to {max} characters")]
    /// 币安 API Key 为空或超过长度上限。
    BinanceApiKeyInvalid {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("binance api secret must be 1 to {max} characters")]
    /// 币安 API Secret 为空或超过长度上限。
    BinanceApiSecretInvalid {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("binance api credentials are invalid or lack futures permission")]
    /// 币安 API 凭证无效或缺少合约权限。
    BinanceCredentialsInvalid,

    #[error("exchange api key must be 1 to {max} characters")]
    /// 交易所 API Key 为空或超过长度上限。
    ExchangeApiKeyInvalid {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("exchange api secret must be 1 to {max} characters")]
    /// 交易所 API Secret 为空或超过长度上限。
    ExchangeApiSecretInvalid {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("OKX passphrase must be 1 to {max} characters")]
    /// OKX Passphrase 为空或超过长度上限。
    ExchangePassphraseInvalid {
        /// 允许的最大字符数。
        max: usize,
    },

    #[error("exchange api credentials are invalid or lack permission")]
    /// 交易所 API 凭证无效或无权限。
    ExchangeCredentialsInvalid,

    #[error("exchange proxy url must be an http(s) url")]
    /// 交易所请求代理地址不是合法 HTTP(S) 地址。
    ExchangeProxyUrlInvalid,

    #[error("backtest time range is invalid")]
    /// 回测开始时间或结束时间不合法。
    BacktestTimeRangeInvalid,

    #[error("backtest interval only supports 1h or 1d")]
    /// 回测 K 线周期不受支持。
    BacktestIntervalInvalid,

    #[error("backtest capital, fee, slippage or position ratio is invalid")]
    /// 回测资金或交易成本参数不合法。
    BacktestParametersInvalid,

    #[error("backtest strategy type is not supported")]
    /// 回测策略类型不受支持。
    BacktestStrategyUnsupported,

    #[error("request body is invalid")]
    /// JSON 请求体无法读取或属于其他未分类的解析错误。
    InvalidJson,

    #[error("request Content-Type must be application/json")]
    /// 请求缺少 `Content-Type: application/json` 或使用了其他媒体类型。
    MissingJsonContentType,

    #[error("request body is not valid JSON")]
    /// 请求体不符合 JSON 语法。
    InvalidJsonSyntax,

    #[error("request body fields do not match the expected schema")]
    /// JSON 语法合法，但字段缺失、多余或类型不匹配。
    InvalidJsonData,

    #[error("query parameters are invalid")]
    /// URL 查询参数无法反序列化。
    InvalidQuery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
/// 可翻译的资源冲突类型。
pub enum ConflictIssue {
    #[error("email already exists")]
    /// 活跃用户邮箱已经存在。
    EmailAlreadyExists,

    #[error("market symbol already exists")]
    /// 行情交易代码已经存在。
    MarketSymbolAlreadyExists,

    #[error("strategy name already exists")]
    /// 活跃策略名称已经存在。
    StrategyNameAlreadyExists,

    #[error("strategy template name already exists")]
    /// 活跃策略模板名称已经存在。
    StrategyTemplateNameAlreadyExists,

    #[error("position already exists for this user and symbol")]
    /// 同一用户下同一交易代码的活跃持仓已经存在。
    PositionAlreadyExists,
}

#[derive(Debug, Error)]
/// 可跨 handler、service 和中间件传播的应用错误。
pub enum AppError {
    #[error("validation failed: {issue}")]
    /// 输入格式或业务校验失败，对外映射为 `422`。
    Validation {
        /// 出错字段名；整体请求错误时为 `None`。
        field: Option<&'static str>,
        /// 结构化校验问题，由 HTTP 层按请求语言翻译。
        issue: ValidationIssue,
    },

    #[error("unauthorized")]
    /// 缺少或提供了错误的认证凭证，对外映射为 `401`。
    Unauthorized,

    #[error("invalid email or password")]
    /// 登录邮箱或密码不匹配，对外映射为 `401`。
    InvalidCredentials,

    #[error("forbidden")]
    /// 已认证但无权访问目标资源，对外映射为 `403`。
    Forbidden,

    #[error("user not found")]
    /// 目标用户不存在或已经被软删除，对外映射为 `404`。
    UserNotFound,

    #[error("market quote not found")]
    /// 目标行情报价不存在，对外映射为 `404`。
    MarketQuoteNotFound,

    #[error("position not found")]
    /// 目标持仓不存在或已经被软删除，对外映射为 `404`。
    PositionNotFound,

    #[error("order not found")]
    /// 目标委托单不存在或已经被软删除，对外映射为 `404`。
    OrderNotFound,

    #[error("strategy not found")]
    /// 目标策略配置不存在或已经被软删除，对外映射为 `404`。
    StrategyNotFound,

    #[error("strategy template not found")]
    /// 目标策略模板不存在或已经被软删除，对外映射为 `404`。
    StrategyTemplateNotFound,

    #[error("backtest not found")]
    /// 目标回测记录不存在，对外映射为 `404`。
    BacktestNotFound,

    #[error("conflict: {0}")]
    /// 请求与现有资源冲突，例如邮箱重复，对外映射为 `409`。
    Conflict(ConflictIssue),

    #[error("exchange rejected request: {message} ({code})")]
    /// 交易所明确拒绝请求（凭证、权限、IP 白名单等），对外映射为 `422`。
    ExchangeAccountRejected {
        /// 交易所返回的错误码。
        code: String,
        /// 交易所返回的错误说明。
        message: String,
    },

    #[error("exchange unavailable")]
    /// 外部行情源不可达或返回了无法识别的响应，对外映射为 `502`。
    ExchangeUnavailable(#[source] anyhow::Error),

    #[error("internal server error")]
    /// 不应向客户端暴露细节的内部错误，对外映射为 `500`。
    Internal(#[source] anyhow::Error),
}

impl AppError {
    /// 创建字段级或请求级结构化校验错误。
    pub fn validation(field: impl Into<Option<&'static str>>, issue: ValidationIssue) -> Self {
        Self::Validation {
            field: field.into(),
            issue,
        }
    }

    /// 创建结构化资源冲突错误。
    pub fn conflict(issue: ConflictIssue) -> Self {
        Self::Conflict(issue)
    }

    /// 包装内部错误并保留完整错误链供服务端日志使用。
    pub fn internal(error: impl Into<anyhow::Error>) -> Self {
        Self::Internal(error.into())
    }
}
