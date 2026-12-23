//! 跨服务复用的字段规范化与校验。
//!
//! 行情、持仓、订单、策略、回测与交易所查询共享同一套基础校验规则，集中维护
//! 可避免服务之间相互引用并保持错误语义一致。

use std::str::FromStr;

use rust_decimal::Decimal;

use crate::error::{AppError, ValidationIssue};

const MAX_PAGE_SIZE: u32 = 100;
const MAX_SYMBOL_LENGTH: usize = 20;
const MAX_PRICE: &str = "1000000000000";
const MAX_CHANGE_PERCENT: &str = "1000";
const MIN_QUANTITY: i64 = 1;
const MAX_QUANTITY: i64 = 1_000_000_000_000;

/// 校验分页参数并返回数据库偏移量。
pub(crate) fn validate_pagination(page: u32, page_size: u32) -> Result<i64, AppError> {
    if page == 0 {
        return Err(AppError::validation("page", ValidationIssue::PageTooSmall));
    }
    if !(1..=MAX_PAGE_SIZE).contains(&page_size) {
        return Err(AppError::validation(
            "page_size",
            ValidationIssue::PageSizeOutOfRange {
                min: 1,
                max: MAX_PAGE_SIZE,
            },
        ));
    }

    let offset = (page - 1)
        .checked_mul(page_size)
        .ok_or_else(|| AppError::validation("page", ValidationIssue::PaginationTooLarge))?;
    Ok(i64::from(offset))
}

/// 清理交易代码两端空白、转换为大写并校验字符集与长度。
pub(crate) fn normalize_symbol(symbol: &str) -> Result<String, AppError> {
    let symbol = symbol.trim().to_ascii_uppercase();
    if symbol.is_empty() {
        return Err(AppError::validation("symbol", ValidationIssue::SymbolEmpty));
    }
    if symbol.chars().count() > MAX_SYMBOL_LENGTH {
        return Err(AppError::validation(
            "symbol",
            ValidationIssue::SymbolTooLong {
                max: MAX_SYMBOL_LENGTH,
            },
        ));
    }
    if !symbol
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '-' | '.' | '_'))
    {
        return Err(AppError::validation(
            "symbol",
            ValidationIssue::SymbolInvalid,
        ));
    }
    Ok(symbol)
}

/// 校验价格：非负、最多 4 位小数且不超过上限。
pub(crate) fn validate_price(price: Decimal) -> Result<Decimal, AppError> {
    let max = Decimal::from_str(MAX_PRICE).expect("static max price is valid");
    if price.is_sign_negative() || price.scale() > 4 || price > max {
        return Err(AppError::validation("price", ValidationIssue::PriceInvalid));
    }
    Ok(price)
}

/// 校验涨跌幅：绝对值不超过上限且最多 4 位小数。
pub(crate) fn validate_change_percent(change_percent: Decimal) -> Result<Decimal, AppError> {
    let limit = Decimal::from_str(MAX_CHANGE_PERCENT).expect("static change limit is valid");
    if change_percent.abs() > limit || change_percent.scale() > 4 {
        return Err(AppError::validation(
            "change_percent",
            ValidationIssue::ChangePercentInvalid,
        ));
    }
    Ok(change_percent)
}

/// 校验数量位于允许的闭区间内。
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

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        normalize_symbol, validate_change_percent, validate_pagination, validate_price,
        validate_quantity,
    };

    #[test]
    fn normalizes_market_symbol() {
        assert_eq!(normalize_symbol("  btc-usdt ").unwrap(), "BTC-USDT");
        assert!(normalize_symbol("   ").is_err());
        assert!(normalize_symbol("bad symbol").is_err());
        assert!(normalize_symbol(&"A".repeat(21)).is_err());
    }

    #[test]
    fn validates_price_and_change_percent_ranges() {
        assert!(validate_price(Decimal::new(12345, 2)).is_ok());
        assert!(validate_price(Decimal::new(-1, 0)).is_err());
        assert!(validate_price(Decimal::new(123456, 5)).is_err());
        assert!(validate_change_percent(Decimal::new(-1234, 1)).is_ok());
        assert!(validate_change_percent(Decimal::new(10001, 1)).is_err());
    }

    #[test]
    fn validates_pagination_and_quantity() {
        assert_eq!(validate_pagination(1, 20).unwrap(), 0);
        assert_eq!(validate_pagination(3, 20).unwrap(), 40);
        assert!(validate_pagination(0, 20).is_err());
        assert!(validate_pagination(1, 0).is_err());
        assert!(validate_pagination(u32::MAX, 2).is_err());

        assert!(validate_quantity(1).is_ok());
        assert!(validate_quantity(0).is_err());
        assert!(validate_quantity(-5).is_err());
    }
}
