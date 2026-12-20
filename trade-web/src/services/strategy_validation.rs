//! 策略配置与策略模板共用的字段规范化与校验。

use serde_json::Value;

use crate::error::{AppError, ValidationIssue};

pub(crate) const MAX_NAME_LENGTH: usize = 100;
pub(crate) const MAX_TYPE_LENGTH: usize = 50;
pub(crate) const MAX_PARAMETERS_LENGTH: usize = 4000;
pub(crate) const MAX_STRATEGY_SYMBOL_LENGTH: usize = 50;
pub(crate) const MAX_PARAM_KEY_LENGTH: usize = 100;
pub(crate) const MAX_PARAM_VALUE_LENGTH: usize = 2000;

pub(crate) fn normalize_strategy_name(raw: &str) -> Result<String, AppError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_LENGTH {
        return Err(AppError::validation(
            "name",
            ValidationIssue::StrategyNameInvalid {
                max: MAX_NAME_LENGTH,
            },
        ));
    }
    Ok(name.to_owned())
}

pub(crate) fn normalize_strategy_type(raw: &str) -> Result<String, AppError> {
    // 策略类型统一使用大写英文标识，例如 GRID、MA_CROSS、MACD。
    let strategy_type = raw.trim().to_ascii_uppercase();
    let valid = !strategy_type.is_empty()
        && strategy_type.chars().count() <= MAX_TYPE_LENGTH
        && strategy_type
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    if !valid {
        return Err(AppError::validation(
            "strategy_type",
            ValidationIssue::StrategyTypeInvalid {
                max: MAX_TYPE_LENGTH,
            },
        ));
    }
    Ok(strategy_type)
}

/// 清理策略交易对两端空白、转换为大写并校验字符集与长度。
///
/// 策略币对允许使用 `/` 分隔，例如 `BTC/USDT`。
pub(crate) fn normalize_strategy_symbol(raw: &str) -> Result<String, AppError> {
    let symbol = raw.trim().to_ascii_uppercase();
    if symbol.is_empty() {
        return Err(AppError::validation("symbol", ValidationIssue::SymbolEmpty));
    }
    if symbol.chars().count() > MAX_STRATEGY_SYMBOL_LENGTH {
        return Err(AppError::validation(
            "symbol",
            ValidationIssue::SymbolTooLong {
                max: MAX_STRATEGY_SYMBOL_LENGTH,
            },
        ));
    }
    if !symbol
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '/' | '-' | '_' | '.'))
    {
        return Err(AppError::validation(
            "symbol",
            ValidationIssue::SymbolInvalid,
        ));
    }
    Ok(symbol)
}

pub(crate) fn validate_parameters(parameters: Value) -> Result<Value, AppError> {
    let invalid = || {
        AppError::validation(
            "parameters",
            ValidationIssue::StrategyParametersInvalid {
                max: MAX_PARAMETERS_LENGTH,
            },
        )
    };
    let Some(object) = parameters.as_object() else {
        return Err(invalid());
    };
    let serialized = serde_json::to_string(&parameters).map_err(|_| invalid())?;
    if serialized.chars().count() > MAX_PARAMETERS_LENGTH {
        return Err(invalid());
    }
    for (key, value) in object {
        if key.trim().is_empty() || key.chars().count() > MAX_PARAM_KEY_LENGTH {
            return Err(invalid());
        }
        let value_text = serde_json::to_string(value).map_err(|_| invalid())?;
        if value_text.chars().count() > MAX_PARAM_VALUE_LENGTH {
            return Err(invalid());
        }
    }
    Ok(parameters)
}

pub(crate) fn serialize_parameters(value: &Value) -> Result<String, AppError> {
    serde_json::to_string(value).map_err(AppError::internal)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        MAX_NAME_LENGTH, normalize_strategy_name, normalize_strategy_symbol,
        normalize_strategy_type, validate_parameters,
    };

    #[test]
    fn normalizes_strategy_fields() {
        assert_eq!(normalize_strategy_name("  均线策略  ").unwrap(), "均线策略");
        assert_eq!(normalize_strategy_type("  MA_Cross ").unwrap(), "MA_CROSS");
        assert_eq!(normalize_strategy_symbol(" btc/usdt ").unwrap(), "BTC/USDT");
        assert_eq!(
            validate_parameters(json!({"fast": 5, "slow": 20})).unwrap(),
            json!({"fast": 5, "slow": 20})
        );
    }

    #[test]
    fn rejects_invalid_strategy_fields() {
        assert!(normalize_strategy_name("   ").is_err());
        assert!(normalize_strategy_name(&"a".repeat(MAX_NAME_LENGTH + 1)).is_err());
        assert!(normalize_strategy_type("ma cross").is_err());
        assert!(normalize_strategy_symbol("   ").is_err());
        assert!(normalize_strategy_symbol("BTC USDT").is_err());
        assert!(normalize_strategy_symbol(&"A".repeat(51)).is_err());
        assert!(validate_parameters(json!([1, 2, 3])).is_err());
        assert!(validate_parameters(json!({"": 1})).is_err());
        assert!(validate_parameters(json!({"too_long": "a".repeat(2001)})).is_err());
    }
}
