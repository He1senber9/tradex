//! API 展示文案的国际化支持。
//!
//! 领域和业务错误只携带稳定的结构化问题类型；本模块根据请求语言将其转换为
//! 面向调用方的中文或英文文案。机器可读错误码不随语言变化。

use std::borrow::Cow;

use crate::error::{AppError, ConflictIssue, ValidationIssue};

/// 服务当前支持的响应语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    /// 简体中文，对应语言标签 `zh-CN`。
    #[default]
    ZhCn,
    /// 美式英语，对应语言标签 `en-US`。
    EnUs,
}

impl Locale {
    /// 未提供 `Accept-Language` 或无法匹配时使用的默认语言。
    pub const DEFAULT: Self = Self::ZhCn;

    /// 返回用于 `Content-Language` 的标准语言标签。
    pub const fn tag(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// 将单个 BCP 47 语言标签解析为受支持的语言。
    ///
    /// 泛化的 `zh` 和 `zh-Hans*` 映射为简体中文；`en` 和 `en-*` 映射为英语。
    /// 其他语言或未支持的地区变体返回 `None`。
    pub fn from_tag(tag: &str) -> Option<Self> {
        let normalized = tag.trim().replace('_', "-").to_ascii_lowercase();
        if normalized == "zh" || normalized == "zh-cn" || normalized.starts_with("zh-hans") {
            Some(Self::ZhCn)
        } else if normalized == "en" || normalized.starts_with("en-") {
            Some(Self::EnUs)
        } else {
            None
        }
    }

    /// 按 `Accept-Language` 的权重选择响应语言。
    ///
    /// 权重相同保持请求头中的先后顺序；`q=0`、非法权重和不受支持的语言会跳过；
    /// 没有可匹配项时返回 `fallback`。
    pub fn negotiate(accept_language: Option<&str>, fallback: Self) -> Self {
        let Some(header) = accept_language else {
            return fallback;
        };

        let mut candidates = Vec::new();
        for (index, item) in header.split(',').enumerate() {
            let mut parts = item.split(';');
            let Some(tag) = parts.next().map(str::trim).filter(|tag| !tag.is_empty()) else {
                continue;
            };

            let mut quality = 1.0_f32;
            let mut valid = true;
            for parameter in parts {
                let Some((name, value)) = parameter.trim().split_once('=') else {
                    continue;
                };
                if !name.trim().eq_ignore_ascii_case("q") {
                    continue;
                }
                match value.trim().parse::<f32>() {
                    Ok(value) if value.is_finite() && (0.0..=1.0).contains(&value) => {
                        quality = value;
                    }
                    _ => {
                        valid = false;
                        break;
                    }
                }
            }

            if !valid || quality <= 0.0 {
                continue;
            }
            if let Some(locale) = Self::from_tag(tag) {
                candidates.push((quality, index, locale));
            }
        }

        candidates.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
        });
        candidates
            .first()
            .map_or(fallback, |(_, _, locale)| *locale)
    }
}

/// 将应用错误翻译成面向调用方的文案。
pub fn translate_error(locale: Locale, error: &AppError) -> Cow<'static, str> {
    match error {
        AppError::Validation { issue, .. } => match issue {
            ValidationIssue::PageTooSmall => match locale {
                Locale::ZhCn => Cow::Borrowed("page 必须大于等于 1"),
                Locale::EnUs => Cow::Borrowed("page must be at least 1"),
            },
            ValidationIssue::PageSizeOutOfRange { min, max } => match locale {
                Locale::ZhCn => Cow::Owned(format!("page_size 必须在 {min} 到 {max} 之间")),
                Locale::EnUs => Cow::Owned(format!("page_size must be between {min} and {max}")),
            },
            ValidationIssue::PaginationTooLarge => match locale {
                Locale::ZhCn => Cow::Borrowed("分页参数过大"),
                Locale::EnUs => Cow::Borrowed("pagination parameters are too large"),
            },
            ValidationIssue::UpdateEmpty => match locale {
                Locale::ZhCn => Cow::Borrowed("至少需要提供一个待更新字段"),
                Locale::EnUs => Cow::Borrowed("at least one field must be provided"),
            },
            ValidationIssue::NameEmpty => match locale {
                Locale::ZhCn => Cow::Borrowed("name 不能为空"),
                Locale::EnUs => Cow::Borrowed("name must not be empty"),
            },
            ValidationIssue::NameTooLong { max } => match locale {
                Locale::ZhCn => Cow::Owned(format!("name 不能超过 {max} 个字符")),
                Locale::EnUs => Cow::Owned(format!("name must not exceed {max} characters")),
            },
            ValidationIssue::EmailInvalid => match locale {
                Locale::ZhCn => Cow::Borrowed("email 格式无效"),
                Locale::EnUs => Cow::Borrowed("email format is invalid"),
            },
            ValidationIssue::PasswordTooShort { min } => match locale {
                Locale::ZhCn => Cow::Owned(format!("password 不能少于 {min} 个字符")),
                Locale::EnUs => {
                    Cow::Owned(format!("password must contain at least {min} characters"))
                }
            },
            ValidationIssue::PasswordTooLong { max } => match locale {
                Locale::ZhCn => Cow::Owned(format!("password 不能超过 {max} 个字符")),
                Locale::EnUs => Cow::Owned(format!("password must not exceed {max} characters")),
            },
            ValidationIssue::UserIdInvalid => match locale {
                Locale::ZhCn => Cow::Borrowed("用户 ID 必须是合法的 UUID"),
                Locale::EnUs => Cow::Borrowed("user id must be a valid UUID"),
            },
            ValidationIssue::MarketQuoteIdInvalid => match locale {
                Locale::ZhCn => Cow::Borrowed("行情 ID 必须是合法的 UUID"),
                Locale::EnUs => Cow::Borrowed("market quote id must be a valid UUID"),
            },
            ValidationIssue::PositionIdInvalid => match locale {
                Locale::ZhCn => Cow::Borrowed("持仓 ID 必须是合法的 UUID"),
                Locale::EnUs => Cow::Borrowed("position id must be a valid UUID"),
            },
            ValidationIssue::OrderIdInvalid => match locale {
                Locale::ZhCn => Cow::Borrowed("委托单 ID 必须是合法的 UUID"),
                Locale::EnUs => Cow::Borrowed("order id must be a valid UUID"),
            },
            ValidationIssue::OrderNotPending => match locale {
                Locale::ZhCn => Cow::Borrowed("只有待成交委托可以变更状态"),
                Locale::EnUs => Cow::Borrowed("only pending orders can change status"),
            },
            ValidationIssue::SymbolEmpty => match locale {
                Locale::ZhCn => Cow::Borrowed("交易代码不能为空"),
                Locale::EnUs => Cow::Borrowed("symbol must not be empty"),
            },
            ValidationIssue::SymbolTooLong { max } => match locale {
                Locale::ZhCn => Cow::Owned(format!("交易代码不能超过 {max} 个字符")),
                Locale::EnUs => Cow::Owned(format!("symbol must not exceed {max} characters")),
            },
            ValidationIssue::SymbolInvalid => match locale {
                Locale::ZhCn => Cow::Borrowed("交易代码包含不支持的字符"),
                Locale::EnUs => Cow::Borrowed("symbol contains unsupported characters"),
            },
            ValidationIssue::PriceInvalid => match locale {
                Locale::ZhCn => Cow::Borrowed("价格必须非负且最多保留 4 位小数"),
                Locale::EnUs => {
                    Cow::Borrowed("price must be non-negative and have at most 4 fractional digits")
                }
            },
            ValidationIssue::ChangePercentInvalid => match locale {
                Locale::ZhCn => Cow::Borrowed("涨跌幅必须在 -1000 到 1000 之间且最多保留 4 位小数"),
                Locale::EnUs => Cow::Borrowed(
                    "change percent must be between -1000 and 1000 with at most 4 fractional digits",
                ),
            },
            ValidationIssue::QuantityOutOfRange { min, max } => match locale {
                Locale::ZhCn => Cow::Owned(format!("持仓数量必须在 {min} 到 {max} 之间")),
                Locale::EnUs => Cow::Owned(format!("quantity must be between {min} and {max}")),
            },
            ValidationIssue::AvgCostInvalid => match locale {
                Locale::ZhCn => Cow::Borrowed("平均成本价必须非负且最多保留 4 位小数"),
                Locale::EnUs => Cow::Borrowed(
                    "average cost must be non-negative and have at most 4 fractional digits",
                ),
            },
            ValidationIssue::InvalidJson => match locale {
                Locale::ZhCn => Cow::Borrowed("请求体格式无效"),
                Locale::EnUs => Cow::Borrowed("invalid JSON request body"),
            },
            ValidationIssue::InvalidQuery => match locale {
                Locale::ZhCn => Cow::Borrowed("查询参数无效"),
                Locale::EnUs => Cow::Borrowed("invalid query parameters"),
            },
        },
        AppError::Unauthorized => match locale {
            Locale::ZhCn => Cow::Borrowed("缺少或提供了无效的访问令牌"),
            Locale::EnUs => Cow::Borrowed("missing or invalid access token"),
        },
        AppError::InvalidCredentials => match locale {
            Locale::ZhCn => Cow::Borrowed("邮箱或密码错误"),
            Locale::EnUs => Cow::Borrowed("invalid email or password"),
        },
        AppError::UserNotFound => match locale {
            Locale::ZhCn => Cow::Borrowed("用户不存在"),
            Locale::EnUs => Cow::Borrowed("user not found"),
        },
        AppError::MarketQuoteNotFound => match locale {
            Locale::ZhCn => Cow::Borrowed("行情报价不存在"),
            Locale::EnUs => Cow::Borrowed("market quote not found"),
        },
        AppError::PositionNotFound => match locale {
            Locale::ZhCn => Cow::Borrowed("持仓不存在"),
            Locale::EnUs => Cow::Borrowed("position not found"),
        },
        AppError::OrderNotFound => match locale {
            Locale::ZhCn => Cow::Borrowed("委托单不存在"),
            Locale::EnUs => Cow::Borrowed("order not found"),
        },
        AppError::Conflict(issue) => match issue {
            ConflictIssue::EmailAlreadyExists => match locale {
                Locale::ZhCn => Cow::Borrowed("邮箱已被使用"),
                Locale::EnUs => Cow::Borrowed("email is already in use"),
            },
            ConflictIssue::MarketSymbolAlreadyExists => match locale {
                Locale::ZhCn => Cow::Borrowed("交易代码已存在"),
                Locale::EnUs => Cow::Borrowed("symbol is already in use"),
            },
            ConflictIssue::PositionAlreadyExists => match locale {
                Locale::ZhCn => Cow::Borrowed("该用户已持有相同交易代码的仓位"),
                Locale::EnUs => Cow::Borrowed("position already exists for this user and symbol"),
            },
        },
        AppError::Internal(_) => match locale {
            Locale::ZhCn => Cow::Borrowed("服务器内部错误"),
            Locale::EnUs => Cow::Borrowed("internal server error"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Locale, translate_error};
    use crate::error::{AppError, ValidationIssue};

    #[test]
    fn negotiates_supported_locales_by_quality() {
        assert_eq!(
            Locale::negotiate(Some("fr-FR, en;q=0.9, zh-CN;q=0.5"), Locale::ZhCn),
            Locale::EnUs
        );
        assert_eq!(
            Locale::negotiate(Some("zh-TW, en;q=0.7"), Locale::ZhCn),
            Locale::EnUs
        );
        assert_eq!(
            Locale::negotiate(Some("en;q=0, zh-CN;q=0.5"), Locale::EnUs),
            Locale::ZhCn
        );
        assert_eq!(Locale::negotiate(Some("fr-FR"), Locale::ZhCn), Locale::ZhCn);
        assert_eq!(Locale::negotiate(None, Locale::EnUs), Locale::EnUs);
    }

    #[test]
    fn translates_structured_errors() {
        let error = AppError::validation(
            "page_size",
            ValidationIssue::PageSizeOutOfRange { min: 1, max: 100 },
        );
        assert_eq!(
            translate_error(Locale::ZhCn, &error),
            "page_size 必须在 1 到 100 之间"
        );
        assert_eq!(
            translate_error(Locale::EnUs, &error),
            "page_size must be between 1 and 100"
        );
    }
}
