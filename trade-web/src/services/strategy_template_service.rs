//! 策略模板配置业务规则和用例。

use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use crate::{
    error::{AppError, ConflictIssue, ValidationIssue},
    repository::{RepositoryError, StrategyTemplateRepository, StrategyTemplateUpdate},
};
use trade_contract::models::strategy_template::{
    CreateStrategyTemplateRequest, ListStrategyTemplatesQuery, StrategyTemplatePage,
    StrategyTemplateResponse, UpdateStrategyTemplateRequest,
};
use trade_domain::models::strategy_template::StrategyTemplate;

use super::{
    strategy_validation::{
        normalize_strategy_name as normalize_name, normalize_strategy_type, serialize_parameters,
        validate_parameters,
    },
    validation::validate_pagination,
};

#[derive(Clone)]
/// 策略模板领域服务。
pub struct StrategyTemplateService {
    repository: Arc<dyn StrategyTemplateRepository>,
}

impl StrategyTemplateService {
    /// 使用指定仓储创建服务。
    pub fn new(repository: Arc<dyn StrategyTemplateRepository>) -> Self {
        Self { repository }
    }

    /// 分页查询活跃策略模板。
    ///
    /// # Errors
    ///
    /// 分页非法或仓储查询失败时返回 [`AppError`]。
    pub async fn list(
        &self,
        query: ListStrategyTemplatesQuery,
    ) -> Result<StrategyTemplatePage, AppError> {
        let offset = validate_pagination(query.page, query.page_size)?;
        let (templates, total) = self
            .repository
            .list(i64::from(query.page_size), offset)
            .await
            .map_err(map_repository_error)?;
        Ok(StrategyTemplatePage {
            items: templates
                .iter()
                .map(StrategyTemplateResponse::from)
                .collect(),
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    /// 查询单个活跃策略模板。
    ///
    /// # Errors
    ///
    /// 模板不存在或仓储查询失败时返回 [`AppError`]。
    pub async fn get(&self, id: Uuid) -> Result<StrategyTemplateResponse, AppError> {
        let template = self
            .repository
            .find_by_id(id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::StrategyTemplateNotFound)?;
        Ok(StrategyTemplateResponse::from(&template))
    }

    /// 校验字段后创建策略模板。
    ///
    /// # Errors
    ///
    /// 字段校验失败、名称冲突或持久化失败时返回 [`AppError`]。
    pub async fn create(
        &self,
        request: CreateStrategyTemplateRequest,
    ) -> Result<StrategyTemplateResponse, AppError> {
        let now = Utc::now();
        let template = StrategyTemplate {
            id: Uuid::new_v4(),
            name: normalize_name(&request.name)?,
            strategy_type: normalize_strategy_type(&request.strategy_type)?,
            default_parameters: validate_parameters(request.default_parameters)?,
            created_at: now,
            updated_at: now,
        };
        self.repository
            .create(template)
            .await
            .map(|template| StrategyTemplateResponse::from(&template))
            .map_err(map_repository_error)
    }

    /// 局部更新策略模板。
    ///
    /// # Errors
    ///
    /// 更新内容为空、字段校验失败、模板不存在、名称冲突或持久化失败时返回
    /// [`AppError`]。
    pub async fn update(
        &self,
        id: Uuid,
        request: UpdateStrategyTemplateRequest,
    ) -> Result<StrategyTemplateResponse, AppError> {
        if request.name.is_none()
            && request.strategy_type.is_none()
            && request.default_parameters.is_none()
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
            return Err(AppError::StrategyTemplateNotFound);
        }

        let name = request.name.as_deref().map(normalize_name).transpose()?;
        let strategy_type = request
            .strategy_type
            .as_deref()
            .map(normalize_strategy_type)
            .transpose()?;
        let default_parameters = request
            .default_parameters
            .map(validate_parameters)
            .transpose()?
            .map(|value| serialize_parameters(&value))
            .transpose()?;

        let updated = self
            .repository
            .update(
                id,
                StrategyTemplateUpdate {
                    name,
                    strategy_type,
                    default_parameters,
                },
            )
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::StrategyTemplateNotFound)?;
        Ok(StrategyTemplateResponse::from(&updated))
    }

    /// 软删除策略模板。
    ///
    /// # Errors
    ///
    /// 模板不存在或仓储操作失败时返回 [`AppError`]。
    pub async fn delete(&self, id: Uuid) -> Result<(), AppError> {
        if self
            .repository
            .delete(id)
            .await
            .map_err(map_repository_error)?
        {
            Ok(())
        } else {
            Err(AppError::StrategyTemplateNotFound)
        }
    }
}

fn map_repository_error(error: RepositoryError) -> AppError {
    match error {
        RepositoryError::Conflict => {
            AppError::conflict(ConflictIssue::StrategyTemplateNameAlreadyExists)
        }
        RepositoryError::Database(error) => AppError::internal(error),
    }
}
