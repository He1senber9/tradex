//! 表现层：gpui-kit 视图。
//!
//! 视图只负责渲染与交互，不直接访问 HTTP；数据通过 [`crate::gateway::Gateway`]
//! 抽象获取。连接由根视图统一建立，再注入到各个功能面板。

pub mod account;
pub mod exchange_accounts;
pub mod market;
#[cfg(test)]
pub(crate) mod metrics;
pub mod network;
pub(crate) mod observation;
pub mod position;
pub mod strategy;
pub mod strategy_template;
pub(crate) mod table;
pub(crate) mod theme;

/// 面板空态的「前往账户管理」回调：由根视图注入，避免面板直接依赖 [`crate::app::TradeApp`]。
pub(crate) type OpenAccountAction = std::rc::Rc<dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)>;

/// 面板共享的连接或操作状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelStatus {
    /// 尚未连接服务。
    Disconnected,
    /// 正在加载数据。
    Loading,
    /// 数据已就绪。
    Ready,
    /// 操作失败并附带错误文案。
    Error(String),
}

impl PanelStatus {
    /// 返回展示给用户的文案。
    pub fn text(&self) -> String {
        match self {
            Self::Disconnected => "尚未连接服务".to_owned(),
            Self::Loading => "加载中…".to_owned(),
            Self::Ready => "就绪".to_owned(),
            Self::Error(error) => error.clone(),
        }
    }

    /// 当前状态是否为错误。
    pub fn is_error(&self) -> bool {
        matches!(self, Self::Error(_))
    }
}
