//! 委托单业务规则和用例。

use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use crate::{
    error::{AppError, ValidationIssue},
    repository::{OrderRepository, OrderStatusUpdate, RepositoryError, UserRepository},
    services::validation::{
        normalize_symbol, validate_pagination, validate_price, validate_quantity,
    },
};
use trade_contract::models::order::{
    CreateOrderRequest, ListOrdersQuery, OrderPage, OrderResponse, UpdateOrderRequest,
};
use trade_domain::models::order::{Order, OrderStatus};

#[derive(Clone)]
/// 委托单领域服务。
pub struct OrderService {
    repository: Arc<dyn OrderRepository>,
    user_repository: Arc<dyn UserRepository>,
}

impl OrderService {
    /// 使用指定委托单仓储和用户仓储创建服务。
    ///
    /// 用户仓储用于在创建委托前确认所属用户存在，不依赖数据库外键。
    pub fn new(
        repository: Arc<dyn OrderRepository>,
        user_repository: Arc<dyn UserRepository>,
    ) -> Self {
        Self {
            repository,
            user_repository,
        }
    }

    /// 校验分页参数并查询一页活跃委托单。
    ///
    /// # Errors
    ///
    /// 页码为 0、页大小超出 `1..=100`、偏移量溢出或仓储查询失败时返回
    /// [`AppError`]。
    pub async fn list(&self, query: ListOrdersQuery) -> Result<OrderPage, AppError> {
        let offset = validate_pagination(query.page, query.page_size)?;
        let status = query.status.map(|status| status.as_str().to_owned());
        let (orders, total) = self
            .repository
            .list(i64::from(query.page_size), offset, query.user_id, status)
            .await
            .map_err(map_repository_error)?;

        Ok(OrderPage {
            items: orders.iter().map(OrderResponse::from).collect(),
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    /// 查询单个活跃委托单。
    ///
    /// # Errors
    ///
    /// 委托单不存在或已删除时返回 [`AppError::OrderNotFound`]；仓储查询失败时
    /// 返回内部错误。
    pub async fn get(&self, id: Uuid) -> Result<OrderResponse, AppError> {
        let order = self
            .repository
            .find_by_id(id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::OrderNotFound)?;
        Ok(OrderResponse::from(&order))
    }

    /// 校验所属用户和字段后创建待成交委托单。
    ///
    /// # Errors
    ///
    /// 用户不存在、字段非法或持久化失败时返回 [`AppError`]。
    pub async fn create(&self, request: CreateOrderRequest) -> Result<OrderResponse, AppError> {
        if self
            .user_repository
            .find_by_id(request.user_id)
            .await
            .map_err(map_repository_error)?
            .is_none()
        {
            return Err(AppError::UserNotFound);
        }

        let now = Utc::now();
        let order = Order {
            id: Uuid::new_v4(),
            user_id: request.user_id,
            symbol: normalize_symbol(&request.symbol)?,
            side: request.side,
            quantity: validate_quantity(request.quantity)?,
            price: validate_price(request.price)?,
            status: OrderStatus::Pending,
            created_at: now,
            updated_at: now,
        };

        self.repository
            .create(order)
            .await
            .map(|order| OrderResponse::from(&order))
            .map_err(map_repository_error)
    }

    /// 将待成交委托更新为成交或已撤单。
    ///
    /// 待成交委托重复提交待成交状态视为幂等成功；已进入终态的委托不允许再次
    /// 变更状态。
    ///
    /// # Errors
    ///
    /// 委托单不存在、状态非法变更或仓储操作失败时返回 [`AppError`]。
    pub async fn update_status(
        &self,
        id: Uuid,
        request: UpdateOrderRequest,
    ) -> Result<OrderResponse, AppError> {
        let order = self
            .repository
            .find_by_id(id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::OrderNotFound)?;

        if order.status != OrderStatus::Pending {
            return Err(AppError::validation(
                "status",
                ValidationIssue::OrderNotPending,
            ));
        }
        if request.status == OrderStatus::Pending {
            return Ok(OrderResponse::from(&order));
        }

        let order = self
            .repository
            .update_status(
                id,
                OrderStatusUpdate {
                    status: request.status,
                },
            )
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::OrderNotFound)?;
        Ok(OrderResponse::from(&order))
    }

    /// 软删除指定委托单。
    ///
    /// # Errors
    ///
    /// 委托单不存在或已删除时返回 [`AppError::OrderNotFound`]；仓储操作失败时
    /// 返回内部错误。
    pub async fn delete(&self, id: Uuid) -> Result<(), AppError> {
        if self
            .repository
            .delete(id)
            .await
            .map_err(map_repository_error)?
        {
            Ok(())
        } else {
            Err(AppError::OrderNotFound)
        }
    }
}

fn map_repository_error(error: RepositoryError) -> AppError {
    AppError::internal(error)
}
