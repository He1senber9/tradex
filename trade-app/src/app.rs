//! 应用组合根：窗口布局、侧边导航与面板装配。
//!
//! 业务状态按模块拆分：会话逻辑在 [`crate::session`]，账户界面在
//! [`crate::ui::account`]，各功能面板在 [`crate::ui`] 下独立维护。

use gpui_kit::component::TitleBar;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, ThemeMode};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use rust_decimal::Decimal;
use trade_contract::models::exchange_account::{ExchangeAccountOverview, ExchangeProfitHistory};
use trade_domain::models::exchange_account::{ExchangeAccountKind, ExchangeProfitRange};
use uuid::Uuid;

use crate::account_store::{self, ExchangeProvider, SavedExchangeAccount};
use crate::gateway::public_market_gateway;
use crate::proxy_store;
use crate::session::AccountSession;
use crate::session_store;
use crate::ui::market::MarketPanel;
use crate::ui::network::NetworkMonitor;
use crate::ui::position::PositionPanel;
use crate::ui::strategy::StrategyPanel;
use crate::ui::strategy_template::StrategyTemplatePanel;

/// 未连接时使用的默认服务地址。
pub(crate) const DEFAULT_BASE_URL: &str = "http://localhost:3000";

/// 应用内可切换的功能页面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// 市场：现货、合约与美股代币。
    Market,
    /// 账户：账户管理与仓位管理。
    Account,
    /// 策略管理与策略模板。
    Strategy,
}

impl Page {
    const ALL: [Page; 3] = [Page::Market, Page::Account, Page::Strategy];

    fn index(self) -> usize {
        match self {
            Self::Market => 0,
            Self::Account => 1,
            Self::Strategy => 2,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Market => "市场",
            Self::Account => "账户",
            Self::Strategy => "策略管理",
        }
    }
}

/// 市场页内部的子模块标签。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarketTab {
    /// 现货市场。
    Spot,
    /// 合约市场。
    Futures,
    /// 美股代币市场。
    UsStockToken,
}

/// 账户页内部的子模块标签。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccountTab {
    /// 账户信息与会话管理。
    Management,
    /// 仓位管理。
    Positions,
}

/// 策略管理页内部的功能标签。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StrategyTab {
    /// 策略配置列表与增删改。
    Config,
    /// 策略模板列表与增删改。
    Templates,
}

/// 应用根视图，持有共享连接信息与各页面子视图。
pub struct TradeApp {
    pub(crate) page: Page,
    pub(crate) base_url: Entity<InputState>,
    pub(crate) token: Entity<InputState>,
    pub(crate) email: Entity<InputState>,
    pub(crate) password: Entity<InputState>,
    pub(crate) session: AccountSession,
    pub(crate) network: NetworkMonitor,
    pub(crate) market: Entity<MarketPanel>,
    pub(crate) futures_market: Entity<MarketPanel>,
    pub(crate) us_stock_token_market: Entity<MarketPanel>,
    pub(crate) positions: Entity<PositionPanel>,
    pub(crate) strategies: Entity<StrategyPanel>,
    pub(crate) strategy_templates: Entity<StrategyTemplatePanel>,
    pub(crate) strategy_tab: StrategyTab,
    pub(crate) market_tab: MarketTab,
    pub(crate) account_tab: AccountTab,
    pub(crate) exchange_accounts: Vec<SavedExchangeAccount>,
    pub(crate) exchange_dialog: Option<ExchangeProvider>,
    pub(crate) exchange_account_kind: ExchangeAccountKind,
    pub(crate) exchange_account_name: Entity<InputState>,
    pub(crate) exchange_api_key: Entity<InputState>,
    pub(crate) exchange_api_secret: Entity<InputState>,
    pub(crate) exchange_passphrase: Entity<InputState>,
    pub(crate) exchange_dialog_error: Option<String>,
    /// 交易所请求代理地址输入框；默认预填本地代理地址。
    pub(crate) exchange_proxy_url: Entity<InputState>,
    /// 交易所请求代理开关；默认关闭。
    pub(crate) exchange_proxy_enabled: bool,
    /// 代理配置保存失败的提示。
    pub(crate) exchange_proxy_error: Option<String>,
    /// 代理配置是否正在保存。
    pub(crate) exchange_proxy_saving: bool,
    pub(crate) selected_exchange_account: Option<Uuid>,
    pub(crate) exchange_overviews: HashMap<Uuid, ExchangeAccountOverview>,
    pub(crate) exchange_overview_errors: HashMap<Uuid, String>,
    pub(crate) exchange_overview_loading: HashSet<Uuid>,
    pub(crate) profit_history_range: ExchangeProfitRange,
    pub(crate) profit_histories: HashMap<Uuid, ExchangeProfitHistory>,
    pub(crate) profit_history_errors: HashMap<Uuid, String>,
    pub(crate) profit_history_loading: HashSet<Uuid>,
    pub(crate) today_profits: HashMap<Uuid, Decimal>,
    pub(crate) profit_chart_plot: Rc<Cell<(f32, f32)>>,
    pub(crate) profit_chart_hover: Option<usize>,
    pub(crate) egress_ip: Option<String>,
    pub(crate) egress_ip_loading: bool,
    pub(crate) egress_ip_error: Option<String>,
    pub(crate) egress_ip_generation: u64,
    pub(crate) session_generation: u64,
    /// 当前主题模式（深色 / 浅色），用于标题栏切换按钮与偏好持久化。
    pub(crate) theme: ThemeMode,
}

impl TradeApp {
    /// 创建根视图及各功能面板子视图。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_remote(window, cx, true)
    }

    /// 测试用离线构造：不读取本地会话/凭证文件，也不启动后台网络请求。
    #[cfg(test)]
    pub(crate) fn new_for_test(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_offline(window, cx, ThemeMode::Dark)
    }

    /// 无头/离线构造：不读取本地会话、账户或代理配置，也不创建网络网关
    /// 或启动任何后台网络请求；主题由调用方传入，避免无头启动读取凭证。
    pub(crate) fn new_offline(
        window: &mut Window,
        cx: &mut Context<Self>,
        theme: ThemeMode,
    ) -> Self {
        let mut app = Self::new_with_remote(window, cx, false);
        app.theme = theme;
        app
    }

    fn new_with_remote(window: &mut Window, cx: &mut Context<Self>, enable_remote: bool) -> Self {
        // 隐藏 macOS 原生红黄绿按钮，三端统一使用应用内自绘窗口按钮。
        #[cfg(target_os = "macos")]
        window.set_native_titlebar_visibility(false);
        let saved_session = enable_remote.then(session_store::load).flatten();
        let initial_base_url = saved_session
            .as_ref()
            .map_or(DEFAULT_BASE_URL, |session| session.base_url.as_str())
            .to_owned();
        let base_url =
            cx.new(|cx| InputState::new(window, cx).default_value(initial_base_url.as_str()));
        let token = cx.new(|cx| InputState::new(window, cx).placeholder("API / 会话 Token"));
        let email = cx.new(|cx| InputState::new(window, cx).placeholder("登录邮箱"));
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("登录密码"));
        let exchange_account_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("子账户名称"));
        let exchange_api_key = cx.new(|cx| InputState::new(window, cx).placeholder("API Key"));
        let exchange_api_secret = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("API Secret");
            state.set_masked(true, window, cx);
            state
        });
        let exchange_passphrase = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Passphrase（OKX 需要）");
            state.set_masked(true, window, cx);
            state
        });
        let exchange_accounts = if enable_remote {
            account_store::load()
        } else {
            Vec::new()
        };
        let saved_proxy = if enable_remote {
            proxy_store::load()
        } else {
            proxy_store::SavedProxySetting::default()
        };
        let exchange_proxy_url =
            cx.new(|cx| InputState::new(window, cx).default_value(saved_proxy.proxy_url.as_str()));
        let exchange_proxy_enabled = saved_proxy.enabled;
        let market = cx.new(|cx| MarketPanel::new(window, cx));
        let futures_market = cx.new(|cx| MarketPanel::new_binance_futures(window, cx));
        let us_stock_token_market = cx.new(|cx| MarketPanel::new_okx_stock_token(window, cx));
        let positions = cx.new(|cx| PositionPanel::new(window, cx));
        let strategies = cx.new(|cx| StrategyPanel::new(window, cx));
        let strategy_templates = cx.new(|cx| StrategyTemplatePanel::new(window, cx));
        // 未登录时也用当前服务地址拉取公开行情与交易所网络延迟。
        let public_gateway = enable_remote
            .then(|| public_market_gateway(&initial_base_url))
            .flatten();
        market.update(cx, |panel, cx| {
            panel.set_exchange_gateway(public_gateway.clone(), cx);
        });
        futures_market.update(cx, |panel, cx| {
            panel.set_exchange_gateway(public_gateway.clone(), cx);
        });
        us_stock_token_market.update(cx, |panel, cx| {
            panel.set_exchange_gateway(public_gateway.clone(), cx);
        });
        let mut app = Self {
            page: Page::Market,
            base_url,
            token,
            email,
            password,
            session: AccountSession::new(),
            network: NetworkMonitor::new(),
            market,
            futures_market,
            us_stock_token_market,
            positions,
            strategies,
            strategy_templates,
            strategy_tab: StrategyTab::Config,
            market_tab: MarketTab::Spot,
            account_tab: AccountTab::Management,
            exchange_accounts,
            exchange_dialog: None,
            exchange_account_kind: ExchangeAccountKind::Spot,
            exchange_account_name,
            exchange_api_key,
            exchange_api_secret,
            exchange_passphrase,
            exchange_dialog_error: None,
            exchange_proxy_url,
            exchange_proxy_enabled,
            exchange_proxy_error: None,
            exchange_proxy_saving: false,
            selected_exchange_account: None,
            exchange_overviews: HashMap::new(),
            exchange_overview_errors: HashMap::new(),
            exchange_overview_loading: HashSet::new(),
            profit_history_range: ExchangeProfitRange::Day,
            profit_histories: HashMap::new(),
            profit_history_errors: HashMap::new(),
            profit_history_loading: HashSet::new(),
            today_profits: HashMap::new(),
            profit_chart_plot: Rc::new(Cell::new((0.0, 0.0))),
            profit_chart_hover: None,
            egress_ip: None,
            egress_ip_loading: false,
            egress_ip_error: None,
            egress_ip_generation: 0,
            session_generation: 0,
            theme: if enable_remote {
                crate::theme_store::load()
            } else {
                crate::theme_store::DEFAULT_THEME
            },
        };
        app.set_network_gateway(public_gateway.clone(), cx);
        // 策略/模板面板空态的「前往账户管理」动作：切换页面并在未连接时打开登录对话框。
        let weak_app = cx.weak_entity();
        let open_account: crate::ui::OpenAccountAction =
            Rc::new(move |_window: &mut Window, cx: &mut App| {
                if let Some(app) = weak_app.upgrade() {
                    app.update(cx, |app, cx| {
                        app.page = Page::Account;
                        app.account_tab = AccountTab::Management;
                        if !app.session.is_connected() {
                            app.session.open_login_dialog();
                        }
                        cx.notify();
                    });
                }
            });
        app.strategies.update(cx, |panel, _| {
            panel.set_open_account_action(open_account.clone());
        });
        app.strategy_templates
            .update(cx, |panel, _| panel.set_open_account_action(open_account));
        if enable_remote && let Some(gateway) = public_gateway {
            app.refresh_egress_ip(gateway, cx);
        }
        if enable_remote && let Some(saved_session) = saved_session {
            app.restore_saved_session(saved_session, cx);
        }
        app
    }

    /// 标题栏主题切换按钮：在深色与浅色主题之间切换并持久化偏好。
    ///
    /// 只更新主题 token，不重建任何面板，切换后当前页面与表单输入保持不变。
    fn theme_toggle_button(&self, cx: &mut Context<Self>) -> Button {
        let next = crate::theme_store::toggle(self.theme);
        let label = match next {
            ThemeMode::Light => "切换到浅色主题",
            _ => "切换到深色主题",
        };
        Button::new("theme-toggle")
            .ghost()
            .xsmall()
            .h(px(24.))
            .label(label)
            .on_click(
                cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                    let next = crate::theme_store::toggle(this.theme);
                    this.theme = next;
                    crate::ui::theme::apply_theme(next, cx);
                    if let Err(error) = crate::theme_store::save(next) {
                        eprintln!("保存主题偏好失败: {error}");
                    }
                    cx.notify();
                }),
            )
    }

    /// 策略管理页标签按钮，选中项使用强调样式。
    fn strategy_tab_button(
        &self,
        tab: StrategyTab,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Button {
        let active = self.strategy_tab == tab;
        let tab_key: usize = match tab {
            StrategyTab::Config => 0,
            StrategyTab::Templates => 1,
        };
        let mut button = Button::new(("strategy-tab", tab_key)).label(label);
        if active {
            button = button.secondary();
        } else {
            button = button.ghost();
        }
        button.on_click(
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                this.strategy_tab = tab;
                cx.notify();
            }),
        )
    }

    /// 市场页子标签按钮。
    fn market_tab_button(
        &self,
        tab: MarketTab,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Button {
        let active = self.market_tab == tab;
        let tab_key: usize = match tab {
            MarketTab::Spot => 0,
            MarketTab::Futures => 1,
            MarketTab::UsStockToken => 2,
        };
        let mut button = Button::new(("market-tab", tab_key)).label(label);
        if active {
            button = button.secondary();
        } else {
            button = button.ghost();
        }
        button.on_click(
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                this.market_tab = tab;
                // 切换市场时清除各面板残留的悬停索引，避免返回旧市场后仍显示旧十字线与旧数据。
                this.market.update(cx, |panel, cx| panel.clear_hover(cx));
                this.futures_market
                    .update(cx, |panel, cx| panel.clear_hover(cx));
                this.us_stock_token_market
                    .update(cx, |panel, cx| panel.clear_hover(cx));
                this.refresh_active_market_panel(cx);
                cx.notify();
            }),
        )
    }

    /// 刷新当前市场子页面的持仓与委托列表，用于切换市场或返回行情页后同步数据。
    fn refresh_active_market_panel(&self, cx: &mut Context<Self>) {
        match self.market_tab {
            MarketTab::Spot => self
                .market
                .update(cx, |panel, cx| panel.refresh_trading_lists(cx)),
            MarketTab::Futures => self
                .futures_market
                .update(cx, |panel, cx| panel.refresh_trading_lists(cx)),
            MarketTab::UsStockToken => self
                .us_stock_token_market
                .update(cx, |panel, cx| panel.refresh_trading_lists(cx)),
        }
    }

    /// 账户页子标签按钮。
    fn account_tab_button(
        &self,
        tab: AccountTab,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Button {
        let active = self.account_tab == tab;
        let tab_key: usize = match tab {
            AccountTab::Management => 0,
            AccountTab::Positions => 1,
        };
        let mut button = Button::new(("account-tab", tab_key)).label(label);
        if active {
            button = button.secondary();
        } else {
            button = button.ghost();
        }
        button.on_click(
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                this.account_tab = tab;
                cx.notify();
            }),
        )
    }

    /// 构建单个导航按钮，选中项使用强调样式。
    fn nav_button(page: Page, current: Page, cx: &mut Context<Self>) -> Button {
        let mut button = Button::new(("nav", page.index())).label(page.label());
        if page == current {
            button = button.secondary();
        } else {
            button = button.ghost();
        }
        button.on_click(
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                this.page = page;
                if page == Page::Market {
                    this.refresh_active_market_panel(cx);
                }
                cx.notify();
            }),
        )
    }
}

impl Render for TradeApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let maximized = window.is_maximized();
        let current = self.page;
        let market = self.market.clone();
        let futures_market = self.futures_market.clone();
        let us_stock_token_market = self.us_stock_token_market.clone();
        let positions = self.positions.clone();
        let strategies = self.strategies.clone();
        let strategy_templates = self.strategy_templates.clone();

        let content: AnyElement = match current {
            Page::Market => {
                let spot_tab = self.market_tab_button(MarketTab::Spot, "现货", cx);
                let futures_tab = self.market_tab_button(MarketTab::Futures, "合约", cx);
                let stock_tab = self.market_tab_button(MarketTab::UsStockToken, "美股代币", cx);
                let active_panel: AnyElement = match self.market_tab {
                    MarketTab::Spot => market.into_any_element(),
                    MarketTab::Futures => futures_market.into_any_element(),
                    MarketTab::UsStockToken => us_stock_token_market.into_any_element(),
                };
                v_flex()
                    .size_full()
                    .child(
                        h_flex()
                            .px_4()
                            .pt_4()
                            .gap_2()
                            .items_center()
                            .child(spot_tab)
                            .child(futures_tab)
                            .child(stock_tab),
                    )
                    .child(div().flex_1().min_h_0().child(active_panel))
                    .into_any_element()
            }
            Page::Strategy => {
                let config_tab = self.strategy_tab_button(StrategyTab::Config, "策略信息", cx);
                let template_tab = self.strategy_tab_button(StrategyTab::Templates, "策略模板", cx);
                let active_panel: AnyElement = match self.strategy_tab {
                    StrategyTab::Config => strategies.into_any_element(),
                    StrategyTab::Templates => strategy_templates.into_any_element(),
                };
                v_flex()
                    .size_full()
                    .child(
                        h_flex()
                            .px_4()
                            .pt_4()
                            .gap_2()
                            .items_center()
                            .child(config_tab)
                            .child(template_tab),
                    )
                    .child(div().flex_1().min_h_0().child(active_panel))
                    .into_any_element()
            }
            Page::Account => {
                let management_tab =
                    self.account_tab_button(AccountTab::Management, "账户管理", cx);
                let position_tab = self.account_tab_button(AccountTab::Positions, "仓位管理", cx);
                let active_panel: AnyElement = match self.account_tab {
                    AccountTab::Management => self.account_view(cx).into_any_element(),
                    AccountTab::Positions => positions.into_any_element(),
                };
                v_flex()
                    .size_full()
                    .child(
                        h_flex()
                            .px_4()
                            .pt_4()
                            .gap_2()
                            .items_center()
                            .child(management_tab)
                            .child(position_tab),
                    )
                    .child(div().flex_1().min_h_0().child(active_panel))
                    .into_any_element()
            }
        };

        let show_login_dialog = current == Page::Account && self.session.dialog_visible();

        let mut root = v_flex()
            .relative()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                TitleBar::new().window_controls(false).pl(px(12.)).child(
                    h_flex()
                        .flex_1()
                        .justify_between()
                        .items_center()
                        .child(div().text_sm().child("Tradex"))
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .child(self.network_button(cx))
                                .child(self.theme_toggle_button(cx))
                                .child(
                                    Button::new("window-minimize")
                                        .ghost()
                                        .xsmall()
                                        .h(px(24.))
                                        .w(px(36.))
                                        .window_control_area(WindowControlArea::Min)
                                        .label("—")
                                        .on_click(
                                            |_: &ClickEvent, window: &mut Window, _: &mut App| {
                                                window.minimize_window();
                                            },
                                        ),
                                )
                                .child(
                                    Button::new("window-maximize")
                                        .ghost()
                                        .xsmall()
                                        .h(px(24.))
                                        .w(px(36.))
                                        .window_control_area(WindowControlArea::Max)
                                        .label(if maximized { "❐" } else { "□" })
                                        .on_click(
                                            |_: &ClickEvent, window: &mut Window, _: &mut App| {
                                                window.zoom_window();
                                            },
                                        ),
                                )
                                .child(
                                    Button::new("window-close")
                                        .ghost()
                                        .xsmall()
                                        .h(px(24.))
                                        .w(px(36.))
                                        .window_control_area(WindowControlArea::Close)
                                        .label("✕")
                                        .on_click(
                                            |_: &ClickEvent, window: &mut Window, _: &mut App| {
                                                window.remove_window();
                                            },
                                        ),
                                ),
                        ),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        v_flex()
                            .id("sidebar")
                            .w(px(200.))
                            .h_full()
                            .p_3()
                            .gap_2()
                            .bg(cx.theme().sidebar)
                            .border_r_1()
                            .border_color(cx.theme().sidebar_border)
                            .child(
                                h_flex()
                                    .id("account-entry")
                                    .gap_2()
                                    .items_center()
                                    .p_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(if current == Page::Account {
                                        cx.theme().border
                                    } else {
                                        transparent_black()
                                    })
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, _: &mut Window, cx| {
                                            this.page = Page::Account;
                                            this.account_tab = AccountTab::Management;
                                            if !this.session.is_connected() {
                                                this.session.open_login_dialog();
                                            }
                                            cx.notify();
                                        },
                                    ))
                                    .child(self.account_avatar(36.))
                                    .child(
                                        v_flex()
                                            .min_w_0()
                                            .child(div().text_sm().child(self.account_summary().0))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("账户管理"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("功能模块"),
                            )
                            .children(
                                Page::ALL
                                    .into_iter()
                                    .map(|page| Self::nav_button(page, current, cx)),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(div().flex_1().min_h_0().child(content)),
                    ),
            );
        if let Some(popup) = self.network_popup(cx) {
            root = root.child(popup);
        }
        if show_login_dialog && self.exchange_dialog.is_none() {
            root = root.child(self.login_dialog(cx));
        }
        if current == Page::Account
            && self.account_tab == AccountTab::Management
            && self.exchange_dialog.is_some()
        {
            root = root.child(self.exchange_login_dialog(cx));
        }
        root
    }
}
