//! 应用根视图：侧边导航、共享连接栏与内容区装配。

use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use trade_core::models::auth::LoginRequest;

use crate::gateway::{Gateway, HttpGateway};
use crate::ui::market::MarketPanel;
use crate::ui::order::OrderPanel;
use crate::ui::position::PositionPanel;
use crate::ui::user::UserPanel;

/// 未连接时使用的默认服务地址。
const DEFAULT_BASE_URL: &str = "http://localhost:3000";

/// 应用内可切换的功能页面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// 用户信息管理。
    Users,
    /// 行情展示与维护。
    Market,
    /// 仓位管理。
    Position,
    /// 委托单管理。
    Orders,
}

impl Page {
    const ALL: [Page; 4] = [Page::Users, Page::Market, Page::Position, Page::Orders];

    fn index(self) -> usize {
        match self {
            Self::Users => 0,
            Self::Market => 1,
            Self::Position => 2,
            Self::Orders => 3,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Users => "用户管理",
            Self::Market => "行情展示",
            Self::Position => "仓位管理",
            Self::Orders => "委托管理",
        }
    }
}

/// 应用根视图，持有共享连接信息与各页面子视图。
pub struct TradeApp {
    page: Page,
    base_url: Entity<InputState>,
    token: Entity<InputState>,
    email: Entity<InputState>,
    password: Entity<InputState>,
    gateway: Option<Arc<dyn Gateway>>,
    connection_status: String,
    connection_error: bool,
    users: Entity<UserPanel>,
    market: Entity<MarketPanel>,
    positions: Entity<PositionPanel>,
    orders: Entity<OrderPanel>,
}

impl TradeApp {
    /// 创建根视图及各功能面板子视图。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let base_url = cx.new(|cx| InputState::new(window, cx).default_value(DEFAULT_BASE_URL));
        let token = cx.new(|cx| InputState::new(window, cx).placeholder("API / 会话 Token"));
        let email = cx.new(|cx| InputState::new(window, cx).placeholder("登录邮箱"));
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("登录密码"));
        let users = cx.new(|cx| UserPanel::new(window, cx));
        let market = cx.new(|cx| MarketPanel::new(window, cx));
        let positions = cx.new(|cx| PositionPanel::new(window, cx));
        let orders = cx.new(|cx| OrderPanel::new(window, cx));
        Self {
            page: Page::Users,
            base_url,
            token,
            email,
            password,
            gateway: None,
            connection_status: "尚未连接服务".to_owned(),
            connection_error: false,
            users,
            market,
            positions,
            orders,
        }
    }

    /// 使用输入的服务地址与 Token 建立共享网关连接。
    fn connect(&mut self, cx: &mut Context<Self>) {
        let base_url = self.base_url.read(cx).value().trim().to_owned();
        let token = self.token.read(cx).value().trim().to_owned();
        if token.is_empty() {
            self.connection_status = "API Token 不能为空".to_owned();
            self.connection_error = true;
            cx.notify();
            return;
        }

        match HttpGateway::new(base_url, token) {
            Ok(gateway) => self.activate_gateway(gateway, "已连接", cx),
            Err(error) => {
                self.connection_status = error.to_string();
                self.connection_error = true;
                cx.notify();
            }
        }
    }

    /// 使用邮箱密码登录并把签发的会话令牌注入所有面板。
    fn login(&mut self, cx: &mut Context<Self>) {
        let base_url = self.base_url.read(cx).value().trim().to_owned();
        let email = self.email.read(cx).value().trim().to_owned();
        let password = self.password.read(cx).value().to_string();
        if email.is_empty() || password.is_empty() {
            self.connection_status = "邮箱和密码不能为空".to_owned();
            self.connection_error = true;
            cx.notify();
            return;
        }

        let Ok(login_gateway) = HttpGateway::new(base_url.clone(), String::new()) else {
            self.connection_status = "服务地址无效".to_owned();
            self.connection_error = true;
            cx.notify();
            return;
        };
        let request = LoginRequest { email, password };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { login_gateway.login(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |app, cx| match result {
                    Ok(response) => match HttpGateway::new(base_url, response.token) {
                        Ok(gateway) => app.activate_gateway(gateway, "已登录", cx),
                        Err(error) => {
                            app.connection_status = error.to_string();
                            app.connection_error = true;
                            cx.notify();
                        }
                    },
                    Err(error) => {
                        app.connection_status = error.to_string();
                        app.connection_error = true;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 撤销当前会话令牌并清除各面板连接。
    fn logout(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.logout() })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |app, cx| match result {
                    Ok(()) => app.disconnect(cx),
                    Err(error) => {
                        app.connection_status = error.to_string();
                        app.connection_error = true;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 激活网关并把同一连接注入全部功能面板。
    fn activate_gateway(&mut self, gateway: HttpGateway, status: &str, cx: &mut Context<Self>) {
        let gateway: Arc<dyn Gateway> = Arc::new(gateway);
        self.gateway = Some(gateway.clone());
        self.connection_status = status.to_owned();
        self.connection_error = false;
        self.users
            .update(cx, |panel, cx| panel.set_gateway(Some(gateway.clone()), cx));
        self.market
            .update(cx, |panel, cx| panel.set_gateway(Some(gateway.clone()), cx));
        self.positions
            .update(cx, |panel, cx| panel.set_gateway(Some(gateway.clone()), cx));
        self.orders
            .update(cx, |panel, cx| panel.set_gateway(Some(gateway), cx));
        cx.notify();
    }

    /// 断开连接并清空各面板数据。
    fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.gateway = None;
        self.connection_status = "尚未连接服务".to_owned();
        self.connection_error = false;
        self.users
            .update(cx, |panel, cx| panel.set_gateway(None, cx));
        self.market
            .update(cx, |panel, cx| panel.set_gateway(None, cx));
        self.positions
            .update(cx, |panel, cx| panel.set_gateway(None, cx));
        self.orders
            .update(cx, |panel, cx| panel.set_gateway(None, cx));
        cx.notify();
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
                cx.notify();
            }),
        )
    }

    /// 共享连接栏，支持 Token 直连或邮箱密码登录。
    fn connection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let status_color = if self.connection_error {
            cx.theme().danger
        } else {
            cx.theme().muted_foreground
        };
        let connected = self.gateway.is_some();

        v_flex()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .w(px(200.))
                            .child(Input::new(&self.base_url).small().aria_label("服务地址")),
                    )
                    .child(
                        div()
                            .w(px(190.))
                            .child(Input::new(&self.token).small().aria_label("API Token")),
                    )
                    .child(
                        Button::new("connect")
                            .primary()
                            .small()
                            .label(if connected { "重新连接" } else { "连接" })
                            .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                                this.connect(cx);
                            })),
                    )
                    .child(
                        Button::new("logout")
                            .small()
                            .label("退出登录")
                            .disabled(!connected)
                            .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                                this.logout(cx);
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(status_color)
                            .child(self.connection_status.clone()),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .w(px(190.))
                            .child(Input::new(&self.email).small().aria_label("登录邮箱")),
                    )
                    .child(
                        div()
                            .w(px(160.))
                            .child(Input::new(&self.password).small().aria_label("登录密码")),
                    )
                    .child(
                        Button::new("login")
                            .small()
                            .label("登录")
                            .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                                this.login(cx);
                            })),
                    ),
            )
    }
}

impl Render for TradeApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.page;
        let users = self.users.clone();
        let market = self.market.clone();
        let positions = self.positions.clone();
        let orders = self.orders.clone();

        let content: AnyElement = match current {
            Page::Users => users.into_any_element(),
            Page::Market => market.into_any_element(),
            Page::Position => positions.into_any_element(),
            Page::Orders => orders.into_any_element(),
        };

        h_flex()
            .size_full()
            .child(
                v_flex()
                    .id("sidebar")
                    .w(px(200.))
                    .h_full()
                    .p_3()
                    .gap_2()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .child(div().text_lg().child("Tradex"))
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
                    .child(self.connection_bar(cx))
                    .child(div().flex_1().min_h_0().child(content)),
            )
    }
}
