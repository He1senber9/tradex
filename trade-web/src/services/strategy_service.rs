//! 策略配置业务规则和用例。

use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use crate::{
    error::{AppError, ConflictIssue, ValidationIssue},
    repository::{RepositoryError, StrategyRepository, StrategyUpdate},
};
use trade_contract::models::strategy::{
    CreateStrategyRequest, ListStrategiesQuery, StrategyPage, StrategyResponse,
    UpdateStrategyRequest,
};
use trade_domain::models::strategy::Strategy;

use super::{
    strategy_validation::{
        normalize_strategy_name as normalize_name, normalize_strategy_symbol,
        normalize_strategy_type, validate_parameters,
    },
    validation::validate_pagination,
};

#[derive(Clone)]
/// 策略配置领域服务。
pub struct StrategyService {
    repository: Arc<dyn StrategyRepository>,
}

impl StrategyService {
    /// 使用指定仓储创建服务。
    pub fn new(repository: Arc<dyn StrategyRepository>) -> Self {
        Self { repository }
    }

    /// 校验分页参数并查询一页活跃策略配置。
    ///
    /// # Errors
    ///
    /// 分页非法或仓储查询失败时返回 [`AppError`]。
    pub async fn list(&self, query: ListStrategiesQuery) -> Result<StrategyPage, AppError> {
        let offset = validate_pagination(query.page, query.page_size)?;
        let (strategies, total) = self
            .repository
            .list(i64::from(query.page_size), offset)
            .await
            .map_err(map_repository_error)?;
        Ok(StrategyPage {
            items: strategies.iter().map(StrategyResponse::from).collect(),
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    /// 查询单个活跃策略配置。
    ///
    /// # Errors
    ///
    /// 策略不存在或仓储查询失败时返回 [`AppError`]。
    pub async fn get(&self, id: Uuid) -> Result<StrategyResponse, AppError> {
        let strategy = self
            .repository
            .find_by_id(id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::StrategyNotFound)?;
        Ok(StrategyResponse::from(&strategy))
    }

    /// 校验字段后创建策略配置。
    ///
    /// # Errors
    ///
    /// 字段校验失败、名称冲突或持久化失败时返回 [`AppError`]。
    pub async fn create(
        &self,
        request: CreateStrategyRequest,
    ) -> Result<StrategyResponse, AppError> {
        let now = Utc::now();
        let strategy = Strategy {
            id: Uuid::new_v4(),
            name: normalize_name(&request.name)?,
            strategy_type: normalize_strategy_type(&request.strategy_type)?,
            symbol: normalize_strategy_symbol(&request.symbol)?,
            parameters: validate_parameters(request.parameters)?,
            created_at: now,
            updated_at: now,
        };
        self.repository
            .create(strategy)
            .await
            .map(|strategy| StrategyResponse::from(&strategy))
            .map_err(map_repository_error)
    }

    /// 局部更新策略配置。
    ///
    /// # Errors
    ///
    /// 更新内容为空、字段校验失败、策略不存在、名称冲突或持久化失败时返回
    /// [`AppError`]。
    pub async fn update(
        &self,
        id: Uuid,
        request: UpdateStrategyRequest,
    ) -> Result<StrategyResponse, AppError> {
        if request.name.is_none()
            && request.strategy_type.is_none()
            && request.symbol.is_none()
            && request.parameters.is_none()
        {
            return Err(AppError::validation(None, ValidationIssue::UpdateEmpty));
        }
        if self
            .repository
            .find_by_id(id)
            .await
            .map_err(map_repository_error)?
            .is_none()
        {
            return Err(AppError::StrategyNotFound);
        }

        let name = request.name.as_deref().map(normalize_name).transpose()?;
        let strategy_type = request
            .strategy_type
            .as_deref()
            .map(normalize_strategy_type)
            .transpose()?;
        let symbol = request
            .symbol
            .as_deref()
            .map(normalize_strategy_symbol)
            .transpose()?;
        let parameters = request.parameters.map(validate_parameters).transpose()?;

        let updated = self
            .repository
            .update(
                id,
                StrategyUpdate {
                    name,
                    strategy_type,
                    symbol,
                    parameters,
                },
            )
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::StrategyNotFound)?;
        Ok(StrategyResponse::from(&updated))
    }

    /// 软删除策略配置。
    ///
    /// # Errors
    ///
    /// 策略不存在或仓储操作失败时返回 [`AppError`]。
    pub async fn delete(&self, id: Uuid) -> Result<(), AppError> {
        if self
            .repository
            .delete(id)
            .await
            .map_err(map_repository_error)?
        {
            Ok(())
        } else {
            Err(AppError::StrategyNotFound)
        }
    }
}

fn map_repository_error(error: RepositoryError) -> AppError {
    match error {
        RepositoryError::Conflict => AppError::conflict(ConflictIssue::StrategyNameAlreadyExists),
        RepositoryError::Database(error) => AppError::internal(error),
    }
}
