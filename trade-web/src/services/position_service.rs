//! 持仓业务规则和用例。

use std::{collections::HashMap, str::FromStr, sync::Arc};

use chrono::Utc;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{
    error::{AppError, ConflictIssue, ValidationIssue},
    models::position::{
        CreatePositionRequest, ListPositionsQuery, Position, PositionPage, PositionResponse,
        UpdatePositionRequest,
    },
    repository::{MarketQuoteRepository, PositionRepository, RepositoryError, UserRepository},
    services::market_service::{normalize_symbol, validate_pagination},
};

const MIN_QUANTITY: i64 = 1;
const MAX_QUANTITY: i64 = 1_000_000_000_000;
const MAX_AVG_COST: &str = "1000000000000";

#[derive(Clone)]
/// 持仓领域服务。
pub struct PositionService {
    repository: Arc<dyn PositionRepository>,
    user_repository: Arc<dyn UserRepository>,
    market_repository: Arc<dyn MarketQuoteRepository>,
}

impl PositionService {
    /// 使用指定持仓、用户和行情仓储创建服务。
    ///
    /// 用户仓储用于在创建持仓前确认所属用户存在，不依赖数据库外键；行情仓储
    /// 用于为持仓响应附加当前价、市值和浮动盈亏。
    pub fn new(
        repository: Arc<dyn PositionRepository>,
        user_repository: Arc<dyn UserRepository>,
        market_repository: Arc<dyn MarketQuoteRepository>,
    ) -> Self {
        Self {
            repository,
            user_repository,
            market_repository,
        }
    }

    /// 校验分页参数并查询一页活跃持仓。
    ///
    /// # Errors
    ///
    /// 页码为 0、页大小超出 `1..=100`、偏移量溢出或仓储查询失败时返回
    /// [`AppError`]。
    pub async fn list(&self, query: ListPositionsQuery) -> Result<PositionPage, AppError> {
        let offset = validate_pagination(query.page, query.page_size)?;
        let (positions, total) = self
            .repository
            .list(i64::from(query.page_size), offset, query.user_id)
            .await
            .map_err(map_repository_error)?;

        Ok(PositionPage {
            items: self.enrich(&positions).await?,
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    /// 查询单个活跃持仓。
    ///
    /// # Errors
    ///
    /// 持仓不存在或已删除时返回 [`AppError::PositionNotFound`]；仓储查询失败时
    /// 返回内部错误。
    pub async fn get(&self, id: Uuid) -> Result<PositionResponse, AppError> {
        let position = self
            .repository
            .find_by_id(id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::PositionNotFound)?;
        self.response_for(&position).await
    }

    /// 校验所属用户和字段后创建持仓。
    ///
    /// # Errors
    ///
    /// 用户不存在、字段非法、同用户同代码持仓重复或持久化失败时返回
    /// [`AppError`]。
    pub async fn create(
        &self,
        request: CreatePositionRequest,
    ) -> Result<PositionResponse, AppError> {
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
        let position = Position {
            id: Uuid::new_v4(),
            user_id: request.user_id,
            symbol: normalize_symbol(&request.symbol)?,
            quantity: validate_quantity(request.quantity)?,
            avg_cost: validate_avg_cost(request.avg_cost)?,
            created_at: now,
            updated_at: now,
        };

        let position = self
            .repository
            .create(position)
            .await
            .map_err(map_position_repository_error)?;
        self.response_for(&position).await
    }

    /// 局部更新持仓数量或平均成本。
    ///
    /// # Errors
    ///
    /// 请求没有提供任何字段、字段格式非法或持仓不存在时返回 [`AppError`]。
    pub async fn update(
        &self,
        id: Uuid,
        request: UpdatePositionRequest,
    ) -> Result<PositionResponse, AppError> {
        if request.quantity.is_none() && request.avg_cost.is_none() {
            return Err(AppError::validation(None, ValidationIssue::UpdateEmpty));
        }

        let quantity = request.quantity.map(validate_quantity).transpose()?;
        let avg_cost = request.avg_cost.map(validate_avg_cost).transpose()?;
        let position = self
            .repository
            .update(id, quantity, avg_cost)
            .await
            .map_err(map_position_repository_error)?
            .ok_or(AppError::PositionNotFound)?;
        self.response_for(&position).await
    }

    /// 软删除指定持仓。
    ///
    /// # Errors
    ///
    /// 持仓不存在或已删除时返回 [`AppError::PositionNotFound`]；仓储操作失败时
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
            Err(AppError::PositionNotFound)
        }
    }

    async fn response_for(&self, position: &Position) -> Result<PositionResponse, AppError> {
        let quotes = self
            .market_repository
            .find_by_symbols(std::slice::from_ref(&position.symbol))
            .await
            .map_err(map_repository_error)?;
        let price = quotes
            .into_iter()
            .find(|quote| quote.symbol == position.symbol)
            .map(|quote| quote.price);
        Ok(PositionResponse::from_position(position, price))
    }

    async fn enrich(&self, positions: &[Position]) -> Result<Vec<PositionResponse>, AppError> {
        if positions.is_empty() {
            return Ok(Vec::new());
        }
        let mut symbols: Vec<String> = positions
            .iter()
            .map(|position| position.symbol.clone())
            .collect();
        symbols.sort();
        symbols.dedup();
        let quotes = self
            .market_repository
            .find_by_symbols(&symbols)
            .await
            .map_err(map_repository_error)?;
        let prices: HashMap<String, Decimal> = quotes
            .into_iter()
            .map(|quote| (quote.symbol, quote.price))
            .collect();
        Ok(positions
            .iter()
            .map(|position| {
                PositionResponse::from_position(position, prices.get(&position.symbol).copied())
            })
            .collect())
    }
}

pub(crate) fn validate_quantity(quantity: i64) -> Result<i64, AppError> {
    if !(MIN_QUANTITY..=MAX_QUANTITY).contains(&quantity) {
        return Err(AppError::validation(
            "quantity",
            ValidationIssue::QuantityOutOfRange {
                min: MIN_QUANTITY,
                max: MAX_QUANTITY,
            },
        ));
    }
    Ok(quantity)
}

fn validate_avg_cost(avg_cost: Decimal) -> Result<Decimal, AppError> {
    let max = Decimal::from_str(MAX_AVG_COST).expect("static max average cost is valid");
    if avg_cost.is_sign_negative() || avg_cost.scale() > 4 || avg_cost > max {
        return Err(AppError::validation(
            "avg_cost",
            ValidationIssue::AvgCostInvalid,
        ));
    }
    Ok(avg_cost)
}

fn map_repository_error(error: RepositoryError) -> AppError {
    AppError::internal(error)
}

fn map_position_repository_error(error: RepositoryError) -> AppError {
    match error {
        RepositoryError::Conflict => AppError::conflict(ConflictIssue::PositionAlreadyExists),
        RepositoryError::Database(error) => AppError::internal(error),
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{validate_avg_cost, validate_quantity};

    #[test]
    fn validates_position_fields() {
        assert!(validate_quantity(1).is_ok());
        assert!(validate_quantity(0).is_err());
        assert!(validate_quantity(-5).is_err());
        assert!(validate_avg_cost(Decimal::new(12345, 2)).is_ok());
        assert!(validate_avg_cost(Decimal::new(-1, 0)).is_err());
        assert!(validate_avg_cost(Decimal::new(123456, 5)).is_err());
    }
}
