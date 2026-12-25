//! 按业务域拆分的网关接口。
//!
//! 每个 UI 面板只依赖自己需要的领域 trait，避免一个“大而全”的接口把行情、
//! 持仓、策略和认证彼此耦合在一起。

use uuid::Uuid;

use trade_contract::models::{
    auth::{LoginRequest, LoginResponse},
    backtest::{BacktestPage, BacktestResponse, CreateBacktestRequest},
    binance::{BinanceAccountPositionsRequest, BinancePositionList},
    exchange_account::{
        ExchangeAccountOverview, ExchangeAccountOverviewRequest, ExchangeEgressIp,
        ExchangeProfitHistory, ExchangeProfitHistoryRequest, ExchangeProxySetting,
        UpdateExchangeProxySettingRequest,
    },
    market::{
        CreateMarketQuoteRequest, ExchangeKlineSeries, ExchangeLatencyList, ExchangeOrderBook,
        ExchangeTicker, MarketQuotePage, MarketQuoteResponse, UpdateMarketQuoteRequest,
    },
    order::OrderPage,
    position::{CreatePositionRequest, PositionPage, PositionResponse, UpdatePositionRequest},
    strategy::{CreateStrategyRequest, StrategyPage, StrategyResponse, UpdateStrategyRequest},
    strategy_template::{
        CreateStrategyTemplateRequest, StrategyTemplatePage, StrategyTemplateResponse,
        UpdateStrategyTemplateRequest,
    },
    user::UserResponse,
};
use trade_domain::models::{
    market::{ExchangeMarket, KlineInterval},
    order::OrderStatus,
};

use super::GatewayError;

/// 登录、退出等会话认证能力。
pub trait AuthGateway: Send + Sync {
    /// 使用邮箱密码登录并获取会话令牌。
    ///
    /// # Errors
    ///
    /// 邮箱或密码错误、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn login(&self, request: LoginRequest) -> Result<LoginResponse, GatewayError>;

    /// 查询当前令牌对应的登录用户，用于恢复本地暂存登录状态。
    ///
    /// # Errors
    ///
    /// 令牌失效时返回 [`GatewayError::Unauthorized`]；服务令牌没有用户身份时
    /// 返回业务错误；网络失败时返回 [`GatewayError::Network`]。
    fn current_user(&self) -> Result<UserResponse, GatewayError>;

    /// 撤销当前会话令牌。
    ///
    /// # Errors
    ///
    /// 认证失败或网络失败时返回 [`GatewayError`]。
    fn logout(&self) -> Result<(), GatewayError>;
}

/// 行情报价与外部交易所行情能力。
pub trait MarketGateway: Send + Sync {
    /// 分页查询行情报价。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn list_market_quotes(
        &self,
        page: u32,
        page_size: u32,
    ) -> Result<MarketQuotePage, GatewayError>;

    /// 查询交易所实时行情快照。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端或行情源错误、交易代码非法或网络失败时返回
    /// [`GatewayError`]。
    fn exchange_ticker(
        &self,
        exchange: ExchangeMarket,
        symbol: &str,
    ) -> Result<ExchangeTicker, GatewayError>;

    /// 查询交易所 K 线序列。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端或行情源错误、交易代码或周期非法或网络失败时返回
    /// [`GatewayError`]。
    fn exchange_klines(
        &self,
        exchange: ExchangeMarket,
        symbol: &str,
        interval: KlineInterval,
        limit: u32,
    ) -> Result<ExchangeKlineSeries, GatewayError>;

    /// 查询交易所盘口快照。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端或行情源错误、交易代码或档位非法或网络失败时返回
    /// [`GatewayError`]。
    fn exchange_depth(
        &self,
        exchange: ExchangeMarket,
        symbol: &str,
        limit: u32,
    ) -> Result<ExchangeOrderBook, GatewayError>;

    /// 查询各交易所网络延迟探测结果。
    ///
    /// # Errors
    ///
    /// 服务端错误或网络失败时返回 [`GatewayError`]。
    fn exchange_latency(&self) -> Result<ExchangeLatencyList, GatewayError>;

    /// 查询服务端访问交易所当前使用的出口 IP。
    ///
    /// # Errors
    ///
    /// 探测失败或网络失败时返回 [`GatewayError`]。
    fn exchange_egress_ip(&self) -> Result<ExchangeEgressIp, GatewayError>;

    /// 创建行情报价。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、交易代码冲突或网络失败时返回 [`GatewayError`]。
    fn create_market_quote(
        &self,
        request: CreateMarketQuoteRequest,
    ) -> Result<MarketQuoteResponse, GatewayError>;

    /// 局部更新行情报价。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、报价不存在或网络失败时返回 [`GatewayError`]。
    fn update_market_quote(
        &self,
        id: Uuid,
        request: UpdateMarketQuoteRequest,
    ) -> Result<MarketQuoteResponse, GatewayError>;

    /// 删除行情报价。
    ///
    /// # Errors
    ///
    /// 认证失败、报价不存在或网络失败时返回 [`GatewayError`]。
    fn delete_market_quote(&self, id: Uuid) -> Result<(), GatewayError>;
}

/// 持仓管理能力。
pub trait PositionGateway: Send + Sync {
    /// 分页查询持仓，可按用户过滤。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn list_positions(
        &self,
        page: u32,
        page_size: u32,
        user_id: Option<Uuid>,
    ) -> Result<PositionPage, GatewayError>;

    /// 创建持仓。
    ///
    /// # Errors
    ///
    /// 认证失败、所属用户不存在、字段校验失败、持仓重复或网络失败时返回
    /// [`GatewayError`]。
    fn create_position(
        &self,
        request: CreatePositionRequest,
    ) -> Result<PositionResponse, GatewayError>;

    /// 局部更新持仓。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、持仓不存在或网络失败时返回 [`GatewayError`]。
    fn update_position(
        &self,
        id: Uuid,
        request: UpdatePositionRequest,
    ) -> Result<PositionResponse, GatewayError>;

    /// 删除持仓。
    ///
    /// # Errors
    ///
    /// 认证失败、持仓不存在或网络失败时返回 [`GatewayError`]。
    fn delete_position(&self, id: Uuid) -> Result<(), GatewayError>;

    /// 使用币安 API 凭证查询币安合约账户当前仓位。
    ///
    /// # Errors
    ///
    /// 认证失败、凭证校验失败、币安拒绝凭证或网络失败时返回 [`GatewayError`]。
    fn binance_positions(
        &self,
        request: BinanceAccountPositionsRequest,
    ) -> Result<BinancePositionList, GatewayError>;
}

/// 委托单只读查询能力。
pub trait OrderGateway: Send + Sync {
    /// 分页查询委托单，可按状态过滤。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn list_orders(
        &self,
        page: u32,
        page_size: u32,
        status: Option<OrderStatus>,
    ) -> Result<OrderPage, GatewayError>;
}

/// 策略回测能力。
pub trait BacktestGateway: Send + Sync {
    /// 执行策略回测。
    ///
    /// # Errors
    ///
    /// 认证失败、参数非法、K 线获取失败或网络失败时返回 [`GatewayError`]。
    fn run_backtest(
        &self,
        request: CreateBacktestRequest,
    ) -> Result<BacktestResponse, GatewayError>;

    /// 分页查询回测历史摘要。
    ///
    /// # Errors
    ///
    /// 认证失败、分页参数非法、服务端错误或网络失败时返回 [`GatewayError`]。
    fn list_backtests(&self, page: u32, page_size: u32) -> Result<BacktestPage, GatewayError>;

    /// 按记录 ID 查询完整回测结果。
    ///
    /// # Errors
    ///
    /// 认证失败、记录不存在、服务端错误或网络失败时返回 [`GatewayError`]。
    fn get_backtest(&self, id: Uuid) -> Result<BacktestResponse, GatewayError>;
}

/// 交易所子账户管理能力。
pub trait ExchangeAccountGateway: Send + Sync {
    /// 查询交易所子账户手续费率与收益概览。
    ///
    /// # Errors
    ///
    /// 认证失败、凭证无效或无权限、服务端错误或网络失败时返回 [`GatewayError`]。
    fn exchange_account_overview(
        &self,
        request: ExchangeAccountOverviewRequest,
    ) -> Result<ExchangeAccountOverview, GatewayError>;

    /// 查询交易所子账户收益波动历史。
    ///
    /// # Errors
    ///
    /// 认证失败、凭证无效或无权限、服务端错误或网络失败时返回 [`GatewayError`]。
    fn exchange_account_profit_history(
        &self,
        request: ExchangeProfitHistoryRequest,
    ) -> Result<ExchangeProfitHistory, GatewayError>;

    /// 更新交易所请求代理配置并立即生效。
    ///
    /// # Errors
    ///
    /// 认证失败、代理地址非法、服务端错误或网络失败时返回 [`GatewayError`]。
    fn update_exchange_proxy_setting(
        &self,
        request: UpdateExchangeProxySettingRequest,
    ) -> Result<ExchangeProxySetting, GatewayError>;
}

/// 策略配置管理能力。
pub trait StrategyGateway: BacktestGateway + Send + Sync {
    /// 分页查询策略配置。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn list_strategies(&self, page: u32, page_size: u32) -> Result<StrategyPage, GatewayError>;

    /// 创建策略配置。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、名称冲突或网络失败时返回 [`GatewayError`]。
    fn create_strategy(
        &self,
        request: CreateStrategyRequest,
    ) -> Result<StrategyResponse, GatewayError>;

    /// 局部更新策略配置。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、策略不存在、名称冲突或网络失败时返回
    /// [`GatewayError`]。
    fn update_strategy(
        &self,
        id: Uuid,
        request: UpdateStrategyRequest,
    ) -> Result<StrategyResponse, GatewayError>;

    /// 删除策略配置。
    ///
    /// # Errors
    ///
    /// 认证失败、策略不存在或网络失败时返回 [`GatewayError`]。
    fn delete_strategy(&self, id: Uuid) -> Result<(), GatewayError>;
}

/// 策略模板管理能力。
pub trait StrategyTemplateGateway: Send + Sync {
    /// 分页查询策略模板。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn list_strategy_templates(
        &self,
        page: u32,
        page_size: u32,
    ) -> Result<StrategyTemplatePage, GatewayError>;

    /// 创建策略模板。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、名称冲突或网络失败时返回 [`GatewayError`]。
    fn create_strategy_template(
        &self,
        request: CreateStrategyTemplateRequest,
    ) -> Result<StrategyTemplateResponse, GatewayError>;

    /// 局部更新策略模板。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、模板不存在、名称冲突或网络失败时返回
    /// [`GatewayError`]。
    fn update_strategy_template(
        &self,
        id: Uuid,
        request: UpdateStrategyTemplateRequest,
    ) -> Result<StrategyTemplateResponse, GatewayError>;

    /// 删除策略模板。
    ///
    /// # Errors
    ///
    /// 认证失败、模板不存在或网络失败时返回 [`GatewayError`]。
    fn delete_strategy_template(&self, id: Uuid) -> Result<(), GatewayError>;
}

/// 完整网关能力集合，供应用根视图统一持有与注入各领域接口。
pub trait Gateway:
    AuthGateway
    + MarketGateway
    + PositionGateway
    + OrderGateway
    + ExchangeAccountGateway
    + BacktestGateway
    + StrategyGateway
    + StrategyTemplateGateway
{
}

impl<T> Gateway for T where
    T: AuthGateway
        + MarketGateway
        + PositionGateway
        + OrderGateway
        + ExchangeAccountGateway
        + BacktestGateway
        + StrategyGateway
        + StrategyTemplateGateway
{
}
