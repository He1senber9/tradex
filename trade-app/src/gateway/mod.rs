//! 桌面客户端访问 `trade-web` 的数据网关层。
//!
//! [`Gateway`] 抽象业务数据访问，使 UI 可以脱离真实 HTTP 实现进行测试。当前
//! 提供阻塞式 `reqwest` 实现，方法运行在 GPUI 后台执行器中。

mod http;

pub use http::HttpGateway;

use thiserror::Error;
use uuid::Uuid;

use trade_core::models::{
    auth::{LoginRequest, LoginResponse},
    market::{
        CreateMarketQuoteRequest, MarketQuotePage, MarketQuoteResponse, UpdateMarketQuoteRequest,
    },
    order::{CreateOrderRequest, OrderPage, OrderResponse, OrderStatus, UpdateOrderRequest},
    position::{CreatePositionRequest, PositionPage, PositionResponse, UpdatePositionRequest},
    user::{CreateUserRequest, UpdateUserRequest, UserPage, UserResponse},
};

#[derive(Debug, Error)]
/// 网关层向应用层暴露的受控错误集合。
pub enum GatewayError {
    #[error("认证失败，请检查 API Token")]
    /// API Token 缺失、无效或服务端拒绝。
    Unauthorized,

    #[error("{message}（{code}）")]
    /// 服务端返回的业务错误，携带稳定错误码与本地化文案。
    Api {
        /// 服务端返回的稳定错误码。
        code: String,
        /// 服务端返回的本地化文案。
        message: String,
    },

    #[error("网络错误：{0}")]
    /// 连接、超时或反序列化失败。
    Network(String),
}

/// 业务数据访问抽象。
pub trait Gateway: Send + Sync {
    /// 分页查询用户列表。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn list_users(&self, page: u32, page_size: u32) -> Result<UserPage, GatewayError>;

    /// 创建一个新用户并返回服务端保存的记录。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、邮箱冲突或网络失败时返回 [`GatewayError`]。
    fn create_user(&self, request: CreateUserRequest) -> Result<UserResponse, GatewayError>;

    /// 局部更新指定用户。
    ///
    /// # Errors
    ///
    /// 认证失败、字段校验失败、邮箱冲突、用户不存在或网络失败时返回
    /// [`GatewayError`]。
    fn update_user(
        &self,
        id: Uuid,
        request: UpdateUserRequest,
    ) -> Result<UserResponse, GatewayError>;

    /// 软删除指定用户。
    ///
    /// # Errors
    ///
    /// 认证失败、用户不存在或网络失败时返回 [`GatewayError`]。
    fn delete_user(&self, id: Uuid) -> Result<(), GatewayError>;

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

    /// 分页查询委托单，可按用户和状态过滤。
    ///
    /// # Errors
    ///
    /// 认证失败、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn list_orders(
        &self,
        page: u32,
        page_size: u32,
        user_id: Option<Uuid>,
        status: Option<OrderStatus>,
    ) -> Result<OrderPage, GatewayError>;

    /// 创建委托单。
    ///
    /// # Errors
    ///
    /// 认证失败、所属用户不存在、字段校验失败或网络失败时返回 [`GatewayError`]。
    fn create_order(&self, request: CreateOrderRequest) -> Result<OrderResponse, GatewayError>;

    /// 更新委托状态。
    ///
    /// # Errors
    ///
    /// 认证失败、状态变更非法、委托单不存在或网络失败时返回 [`GatewayError`]。
    fn update_order(
        &self,
        id: Uuid,
        request: UpdateOrderRequest,
    ) -> Result<OrderResponse, GatewayError>;

    /// 删除委托单。
    ///
    /// # Errors
    ///
    /// 认证失败、委托单不存在或网络失败时返回 [`GatewayError`]。
    fn delete_order(&self, id: Uuid) -> Result<(), GatewayError>;

    /// 使用邮箱密码登录并获取会话令牌。
    ///
    /// # Errors
    ///
    /// 邮箱或密码错误、服务端业务错误或网络失败时返回 [`GatewayError`]。
    fn login(&self, request: LoginRequest) -> Result<LoginResponse, GatewayError>;

    /// 撤销当前会话令牌。
    ///
    /// # Errors
    ///
    /// 认证失败或网络失败时返回 [`GatewayError`]。
    fn logout(&self) -> Result<(), GatewayError>;
}
