//! 行情报价业务规则和用例。

use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use crate::{
    error::{AppError, ConflictIssue, ValidationIssue},
    repository::{MarketQuoteRepository, MarketQuoteUpdate, RepositoryError},
};
use trade_contract::models::market::{
    CreateMarketQuoteRequest, ListMarketQuotesQuery, MarketQuotePage, MarketQuoteResponse,
    UpdateMarketQuoteRequest,
};
use trade_domain::models::market::MarketQuote;

use super::validation::{
    normalize_symbol, validate_change_percent, validate_pagination, validate_price,
};

const MAX_NAME_LENGTH: usize = 100;

#[derive(Clone)]
/// 行情报价领域服务。
pub struct MarketQuoteService {
    repository: Arc<dyn MarketQuoteRepository>,
}

impl MarketQuoteService {
    /// 使用指定仓储创建行情服务。
    pub fn new(repository: Arc<dyn MarketQuoteRepository>) -> Self {
        Self { repository }
    }

    /// 校验分页参数并查询一页行情报价。
    ///
    /// # Errors
    ///
    /// 页码为 0、页大小超出 `1..=100`、偏移量溢出或仓储查询失败时返回
    /// [`AppError`]。
    pub async fn list(&self, query: ListMarketQuotesQuery) -> Result<MarketQuotePage, AppError> {
        let offset = validate_pagination(query.page, query.page_size)?;
        let (quotes, total) = self
            .repository
            .list(i64::from(query.page_size), offset)
            .await
            .map_err(map_repository_error)?;

        Ok(MarketQuotePage {
            items: quotes.iter().map(MarketQuoteResponse::from).collect(),
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    /// 查询单个行情报价。
    ///
    /// # Errors
    ///
    /// 报价不存在时返回 [`AppError::MarketQuoteNotFound`]；仓储查询失败时返回
    /// 内部错误。
    pub async fn get(&self, id: Uuid) -> Result<MarketQuoteResponse, AppError> {
        let quote = self
            .repository
            .find_by_id(id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::MarketQuoteNotFound)?;
        Ok(MarketQuoteResponse::from(&quote))
    }

    /// 规范化输入并创建行情报价。
    ///
    /// # Errors
    ///
    /// 字段不合法时返回校验错误；交易代码重复时返回冲突错误；持久化失败时返回
    /// 内部错误。
    pub async fn create(
        &self,
        request: CreateMarketQuoteRequest,
    ) -> Result<MarketQuoteResponse, AppError> {
        let now = Utc::now();
        let quote = MarketQuote {
            id: Uuid::new_v4(),
            symbol: normalize_symbol(&request.symbol)?,
            name: normalize_quote_name(&request.name)?,
            price: validate_price(request.price)?,
            change_percent: validate_change_percent(request.change_percent)?,
            created_at: now,
            updated_at: now,
        };

        self.repository
            .create(quote)
            .await
            .map(|quote| MarketQuoteResponse::from(&quote))
            .map_err(map_repository_error)
    }

    /// 局部更新行情报价。
    ///
    /// # Errors
    ///
    /// 请求没有提供任何字段、字段格式非法或报价不存在时返回 [`AppError`]。
    pub async fn update(
        &self,
        id: Uuid,
        request: UpdateMarketQuoteRequest,
    ) -> Result<MarketQuoteResponse, AppError> {
        if request.name.is_none() && request.price.is_none() && request.change_percent.is_none() {
            return Err(AppError::validation(None, ValidationIssue::UpdateEmpty));
        }

        let name = request
            .name
            .as_deref()
            .map(normalize_quote_name)
            .transpose()?;
        let price = request.price.map(validate_price).transpose()?;
        let change_percent = request
            .change_percent
            .map(validate_change_percent)
            .transpose()?;

        let quote = self
            .repository
            .update(
                id,
                MarketQuoteUpdate {
                    name,
                    price,
                    change_percent,
                },
            )
            .await
            .map_err(map_repository_error)?
            .ok_or(AppError::MarketQuoteNotFound)?;
        Ok(MarketQuoteResponse::from(&quote))
    }

    /// 删除指定行情报价。
    ///
    /// # Errors
    ///
    /// 报价不存在时返回 [`AppError::MarketQuoteNotFound`]；仓储操作失败时返回
    /// 内部错误。
    pub async fn delete(&self, id: Uuid) -> Result<(), AppError> {
        if self
            .repository
            .delete(id)
            .await
            .map_err(map_repository_error)?
        {
            Ok(())
        } else {
            Err(AppError::MarketQuoteNotFound)
        }
    }
}

fn normalize_quote_name(name: &str) -> Result<String, AppError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::validation("name", ValidationIssue::NameEmpty));
    }
    if name.chars().count() > MAX_NAME_LENGTH {
        return Err(AppError::validation(
            "name",
            ValidationIssue::NameTooLong {
                max: MAX_NAME_LENGTH,
            },
        ));
    }
    Ok(name.to_owned())
}

fn map_repository_error(error: RepositoryError) -> AppError {
    match error {
        RepositoryError::Conflict => AppError::conflict(ConflictIssue::MarketSymbolAlreadyExists),
        RepositoryError::Database(error) => AppError::internal(error),
    }
}
