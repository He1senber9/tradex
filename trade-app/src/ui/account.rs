//! 账户管理页面与未登录登录对话框。
//!
//! 视图只读取 [`crate::session::AccountSession`] 状态并触发登录/退出动作，不直接访问网络。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use crate::app::TradeApp;

impl TradeApp {
    /// 未登录时在账户管理页弹出的登录对话框。
    pub(crate) fn login_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let status_color = if self.session.is_error() {
            cx.theme().danger_foreground
        } else {
            cx.theme().muted_foreground
        };

        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(
                v_flex()
                    .w(px(460.))
                    .gap_3()
                    .p_5()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .child(div().text_lg().child("登录账户"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("登录后即可管理账户与查看个人数据。"),
                    )
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("邮箱密码登录"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .child(Input::new(&self.email).small().aria_label("登录邮箱")),
                            )
                            .child(
                                div().w_full().child(
                                    Input::new(&self.password).small().aria_label("登录密码"),
                                ),
                            )
                            .child(
                                Button::new("login")
                                    .primary()
                                    .small()
                                    .label("登录")
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, _: &mut Window, cx| {
                                            this.login(cx);
                                        },
                                    )),
                            ),
                    )
                    .child(div().h(px(1.)).w_full().bg(cx.theme().border))
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("或使用 API Token 连接"),
                            )
                            .child(
                                div().w_full().child(
                                    Input::new(&self.base_url).small().aria_label("服务地址"),
                                ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .child(Input::new(&self.token).small().aria_label("API Token")),
                            )
                            .child(Button::new("connect").small().label("连接").on_click(
                                cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                                    this.connect(cx);
                                }),
                            )),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(status_color)
                                    .child(self.session.status().to_owned()),
                            )
                            .child(
                                Button::new("login-later")
                                    .ghost()
                                    .small()
                                    .label("稍后再说")
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, _: &mut Window, cx| {
                                            this.session.close_login_dialog();
                                            cx.notify();
                                        },
                                    )),
                            ),
                    ),
            )
    }

    /// 账户展示名称与说明，用于左上角头像与账户管理页。
    pub(crate) fn account_summary(&self) -> (String, String) {
        self.session.summary()
    }

    /// 构建当前账户头像；未登录时显示默认用户图标。
    pub(crate) fn account_avatar(&self, size: f32) -> Avatar {
        let mut avatar = Avatar::new().with_size(px(size));
        if let Some(name) = self.session.avatar_name() {
            avatar = avatar.name(name);
        }
        avatar
    }

    /// 账户管理页面：展示当前账户信息与会话状态。
    pub(crate) fn account_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.session.is_connected();
        let (title, subtitle) = self.account_summary();
        let mode = self.session.mode_label();
        let base_url = self.base_url.read(cx).value().trim().to_owned();
        let status_color = if self.session.is_error() {
            cx.theme().danger_foreground
        } else {
            cx.theme().muted_foreground
        };
        let egress_ip = if self.egress_ip_loading {
            "获取中…".to_owned()
        } else if let Some(ip) = &self.egress_ip {
            ip.clone()
        } else if let Some(error) = &self.egress_ip_error {
            format!("获取失败：{error}")
        } else {
            "—".to_owned()
        };

        v_flex()
            .id("account-management-scroll")
            .size_full()
            .p_4()
            .gap_3()
            .overflow_y_scroll()
            .child(self.profit_chart_card(cx))
            .child(
                v_flex()
                    .gap_4()
                    .p_4()
                    .border_1()
                    .rounded_md()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(self.account_avatar(56.))
                            .child(
                                v_flex().gap_1().child(div().text_lg().child(title)).child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(subtitle),
                                ),
                            ),
                    )
                    .child(div().h(px(1.)).w_full().bg(cx.theme().border))
                    .child(info_row("服务地址", base_url, cx))
                    .child(info_row("当前出口 IP", egress_ip, cx))
                    .child(info_row("连接方式", mode.to_owned(), cx))
                    .child(info_row("连接状态", self.session.status().to_owned(), cx)),
            )
            .child(self.exchange_proxy_config_card(cx))
            .child(self.exchange_account_list(cx))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(if connected {
                        Button::new("account-logout")
                            .danger()
                            .small()
                            .label("退出登录")
                            .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                                this.logout(cx);
                            }))
                    } else {
                        Button::new("account-login")
                            .primary()
                            .small()
                            .label("登录 / 连接")
                            .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                                this.session.open_login_dialog();
                                cx.notify();
                            }))
                    })
                    .child(
                        div()
                            .text_sm()
                            .text_color(status_color)
                            .child(if connected {
                                "退出登录后可重新登录或使用 Token 连接。"
                            } else {
                                "尚未登录，请完成登录后管理账户。"
                            }),
                    ),
            )
    }
}

impl TradeApp {
    /// 交易所请求代理配置卡片：代理地址输入、开关与保存。
    pub(crate) fn exchange_proxy_config_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let enabled = self.exchange_proxy_enabled;
        let muted = cx.theme().muted_foreground;
        let mut toggle = Button::new("toggle-exchange-proxy")
            .small()
            .label(if enabled {
                "开关：已开启"
            } else {
                "开关：已关闭"
            });
        toggle = if enabled {
            toggle.primary()
        } else {
            toggle.ghost()
        };
        let mut card = v_flex()
            .w_full()
            .gap_2()
            .p_4()
            .border_1()
            .rounded_md()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(div().text_lg().child("代理配置"))
                    .child(toggle.on_click(cx.listener(
                        |this, _: &ClickEvent, _: &mut Window, cx| {
                            this.toggle_exchange_proxy(cx);
                        },
                    ))),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("默认关闭：关闭时所有外部网络请求一律直连，不走任何代理；开启后行情、账户、延迟探测、出口 IP 与 WebSocket 行情流等所有外部请求统一走下方代理地址。"),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.exchange_proxy_url).small().aria_label("代理地址")),
                    )
                    .child(
                        Button::new("save-exchange-proxy")
                            .small()
                            .label(if self.exchange_proxy_saving {
                                "保存中…"
                            } else {
                                "保存"
                            })
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, _: &mut Window, cx| {
                                    this.save_exchange_proxy_setting(cx);
                                },
                            )),
                    ),
            );
        if let Some(error) = &self.exchange_proxy_error {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger_foreground)
                    .child(error.clone()),
            );
        }
        card
    }
}

/// 账户管理页中的一行信息。
fn info_row(label: &'static str, value: String, cx: &App) -> impl IntoElement {
    h_flex()
        .gap_3()
        .items_center()
        .child(
            div()
                .w(px(96.))
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().text_sm().child(value))
}
