#![deny(missing_docs)]
#![warn(clippy::missing_errors_doc)]
#![warn(clippy::missing_panics_doc)]
//! `trade-core` 的共享领域兼容门面。
//!
//! 领域实体与应用错误位于 `trade-domain`，HTTP 契约与国际化文案位于
//! `trade-contract`。本 crate 只按既有路径重新导出两者，使 `trade-web` 与
//! `trade-app` 可以平滑迁移到直接依赖分层 crate；门面本身不包含任何传输层或
//! 存储层实现。

pub use trade_contract::i18n;
pub use trade_domain::error;

/// 兼容既有 `models::*` 路径的领域与契约模型门面。
pub mod models {
    /// 登录认证会话实体与登录请求/响应契约。
    pub mod auth {
        pub use trade_contract::models::auth::*;
        pub use trade_domain::models::auth::*;
    }

    /// 策略回测请求与结果契约。
    pub mod backtest {
        pub use trade_contract::models::backtest::*;
        pub use trade_domain::models::backtest::*;
    }

    /// 币安账户仓位领域模型与查询契约。
    pub mod binance {
        pub use trade_contract::models::binance::*;
        pub use trade_domain::models::binance::*;
    }

    /// 交易所账户领域枚举与查询/代理/收益契约。
    pub mod exchange_account {
        pub use trade_contract::models::exchange_account::*;
        pub use trade_domain::models::exchange_account::*;
    }

    /// 行情报价领域模型与公开行情契约。
    pub mod market {
        pub use trade_contract::models::market::*;
        pub use trade_domain::models::market::*;
    }

    /// 委托单领域模型与请求/响应契约。
    pub mod order {
        pub use trade_contract::models::order::*;
        pub use trade_domain::models::order::*;
    }

    /// 持仓领域模型与请求/响应契约。
    pub mod position {
        pub use trade_contract::models::position::*;
        pub use trade_domain::models::position::*;
    }

    /// 策略配置领域模型与请求/响应契约。
    pub mod strategy {
        pub use trade_contract::models::strategy::*;
        pub use trade_domain::models::strategy::*;
    }

    /// 策略模板领域模型与请求/响应契约。
    pub mod strategy_template {
        pub use trade_contract::models::strategy_template::*;
        pub use trade_domain::models::strategy_template::*;
    }

    /// 用户领域模型与请求/响应契约。
    pub mod user {
        pub use trade_contract::models::user::*;
        pub use trade_domain::models::user::*;
    }
}
