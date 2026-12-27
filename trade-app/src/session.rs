//! 账户会话：连接、登录、退出与网关注入。
//!
//! 本模块只关心“当前会话是否有凭据”以及登录/退出生命周期，不负责渲染账户
//! 页面；视图位于 [`crate::ui::account`]。

use std::sync::Arc;

use gpui_kit::*;

use trade_contract::models::auth::LoginRequest;
use trade_contract::models::user::UserResponse;

use crate::app::{AccountTab, DEFAULT_BASE_URL, Page, TradeApp};
use crate::gateway::{
    AuthGateway, Gateway, GatewayError, HttpGateway, MarketGateway, OrderGateway, PositionGateway,
    StrategyGateway, StrategyTemplateGateway, public_market_gateway,
};
use crate::session_store::{self, SavedSession};

/// 当前账户会话状态。
pub struct AccountSession {
    gateway: Option<Arc<dyn Gateway>>,
    user: Option<UserResponse>,
    status: String,
    error: bool,
    login_dialog_open: bool,
}

impl AccountSession {
    /// 创建初始的未连接会话。
    pub fn new() -> Self {
        Self {
            gateway: None,
            user: None,
            status: "尚未连接服务".to_owned(),
            error: false,
            login_dialog_open: false,
        }
    }

    /// 是否已经建立可用连接。
    pub fn is_connected(&self) -> bool {
        self.gateway.is_some()
    }

    /// 是否通过邮箱密码登录（区别于服务 Token）。
    pub fn is_user_session(&self) -> bool {
        self.user.is_some()
    }

    /// 返回当前共享网关，供账户管理等模块发起请求。
    pub(crate) fn gateway(&self) -> Option<Arc<dyn Gateway>> {
        self.gateway.clone()
    }

    /// 当前连接状态文案。
    pub fn status(&self) -> &str {
        &self.status
    }

    /// 当前状态是否为错误。
    pub fn is_error(&self) -> bool {
        self.error
    }

    /// 未登录时登录对话框是否应该显示。
    pub fn dialog_visible(&self) -> bool {
        !self.is_connected() && self.login_dialog_open
    }

    /// 打开登录对话框。
    pub fn open_login_dialog(&mut self) {
        self.login_dialog_open = true;
    }

    /// 关闭登录对话框。
    pub fn close_login_dialog(&mut self) {
        self.login_dialog_open = false;
    }

    /// 账户展示名称与说明，用于头像与账户管理页。
    pub fn summary(&self) -> (String, String) {
        if let Some(user) = &self.user {
            (user.name.clone(), user.email.clone())
        } else if self.is_connected() {
            (
                "服务 Token".to_owned(),
                "使用共享 API Token 连接".to_owned(),
            )
        } else {
            (
                "未登录".to_owned(),
                "登录后可管理子账户与连接状态".to_owned(),
            )
        }
    }

    /// 头像使用的名称；未登录返回 `None` 以显示默认用户图标。
    pub fn avatar_name(&self) -> Option<String> {
        if let Some(user) = &self.user {
            Some(user.name.clone())
        } else if self.is_connected() {
            Some("Token".to_owned())
        } else {
            None
        }
    }

    /// 当前连接方式说明。
    pub fn mode_label(&self) -> &'static str {
        if self.is_user_session() {
            "邮箱密码登录（用户会话）"
        } else if self.is_connected() {
            "共享 API Token"
        } else {
            "未连接"
        }
    }
}

impl Default for AccountSession {
    fn default() -> Self {
        Self::new()
    }
}

impl TradeApp {
    /// 使用输入的服务地址与 Token 建立共享网关连接。
    pub(crate) fn connect(&mut self, cx: &mut Context<Self>) {
        let base_url = self.base_url.read(cx).value().trim().to_owned();
        let token = self.token.read(cx).value().trim().to_owned();
        if token.is_empty() {
            self.session.status = "API Token 不能为空".to_owned();
            self.session.error = true;
            cx.notify();
            return;
        }

        match HttpGateway::new(base_url.clone(), token.clone()) {
            Ok(gateway) => {
                let saved = SavedSession { base_url, token };
                if let Err(error) = session_store::save(&saved) {
                    eprintln!("保存登录状态失败：{error}");
                }
                self.activate_gateway(gateway, "已连接", None, cx);
            }
            Err(error) => {
                self.session.status = error.to_string();
                self.session.error = true;
                cx.notify();
            }
        }
    }

    /// 使用邮箱密码登录并把签发的会话令牌注入所有面板。
    pub(crate) fn login(&mut self, cx: &mut Context<Self>) {
        let base_url = self.base_url.read(cx).value().trim().to_owned();
        let email = self.email.read(cx).value().trim().to_owned();
        let password = self.password.read(cx).value().to_string();
        if email.is_empty() || password.is_empty() {
            self.session.status = "邮箱和密码不能为空".to_owned();
            self.session.error = true;
            cx.notify();
            return;
        }

        let Ok(login_gateway) = HttpGateway::new(base_url.clone(), String::new()) else {
            self.session.status = "服务地址无效".to_owned();
            self.session.error = true;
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
                    Ok(response) => {
                        let token = response.token.clone();
                        let saved = SavedSession {
                            base_url: base_url.clone(),
                            token,
                        };
                        if let Err(error) = session_store::save(&saved) {
                            eprintln!("保存登录状态失败：{error}");
                        }
                        match HttpGateway::new(base_url, response.token) {
                            Ok(gateway) => {
                                app.activate_gateway(gateway, "已登录", Some(response.user), cx);
                            }
                            Err(error) => {
                                app.session.status = error.to_string();
                                app.session.error = true;
                                cx.notify();
                            }
                        }
                    }
                    Err(error) => {
                        app.session.status = error.to_string();
                        app.session.error = true;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 撤销当前会话令牌并清除各面板连接。
    pub(crate) fn logout(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.session.gateway.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.logout() })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |app, cx| {
                    session_store::clear();
                    match result {
                        Ok(()) | Err(GatewayError::Unauthorized) => app.disconnect(cx),
                        Err(error) => {
                            app.disconnect(cx);
                            app.session.status =
                                format!("本地登录状态已清除，服务端注销失败：{error}");
                            app.session.error = true;
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
    }

    /// 校验本地暂存的会话令牌；有效则恢复连接，失效则清理并跳到登录页。
    pub(crate) fn restore_saved_session(&mut self, saved: SavedSession, cx: &mut Context<Self>) {
        let Ok(gateway) = HttpGateway::new(saved.base_url.clone(), saved.token.clone()) else {
            session_store::clear();
            self.disconnect(cx);
            self.page = Page::Account;
            self.account_tab = AccountTab::Management;
            self.session.status = "暂存的登录信息无效，请重新登录".to_owned();
            self.session.error = true;
            self.session.open_login_dialog();
            cx.notify();
            return;
        };
        let generation = self.session_generation;
        self.session.status = "正在恢复登录状态…".to_owned();
        self.session.error = false;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let check_gateway = gateway.clone();
            let result = cx
                .background_executor()
                .spawn(async move { check_gateway.current_user() })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |app, cx| {
                    if app.session_generation != generation {
                        return;
                    }
                    match result {
                        Ok(user) => {
                            app.activate_gateway(gateway, "已登录（自动恢复）", Some(user), cx);
                        }
                        Err(GatewayError::Api { ref code, .. }) if code == "FORBIDDEN" => {
                            app.activate_gateway(gateway, "已连接（自动恢复）", None, cx);
                        }
                        Err(GatewayError::Unauthorized) => {
                            session_store::clear();
                            app.disconnect(cx);
                            app.page = Page::Account;
                            app.account_tab = AccountTab::Management;
                            app.session.status = "登录已失效，请重新登录".to_owned();
                            app.session.error = true;
                            app.session.open_login_dialog();
                            cx.notify();
                        }
                        Err(error) => {
                            app.session.status = format!("自动恢复登录失败：{error}");
                            app.session.error = true;
                            app.page = Page::Account;
                            app.account_tab = AccountTab::Management;
                            app.session.open_login_dialog();
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
    }

    /// 激活网关并把同一连接注入全部功能面板。
    fn activate_gateway(
        &mut self,
        gateway: HttpGateway,
        status: &str,
        account_user: Option<UserResponse>,
        cx: &mut Context<Self>,
    ) {
        self.session_generation = self.session_generation.wrapping_add(1);
        let gateway: Arc<dyn Gateway> = Arc::new(gateway);
        self.session.gateway = Some(gateway.clone());
        self.session.user = account_user;
        self.session.status = status.to_owned();
        self.session.error = false;
        self.session.login_dialog_open = false;
        let market_gateway: Arc<dyn MarketGateway> = gateway.clone();
        let egress_gateway = market_gateway.clone();
        let position_gateway: Arc<dyn PositionGateway> = gateway.clone();
        let order_gateway: Arc<dyn OrderGateway> = gateway.clone();
        let strategy_gateway: Arc<dyn StrategyGateway> = gateway.clone();
        let strategy_template_gateway: Arc<dyn StrategyTemplateGateway> = gateway.clone();
        self.set_network_gateway(Some(market_gateway.clone()), cx);
        self.refresh_egress_ip(egress_gateway, cx);
        self.sync_exchange_proxy_setting(cx);
        self.refresh_all_exchange_overviews(cx);
        self.refresh_all_profit_histories(cx);
        self.market.update(cx, |panel, cx| {
            panel.set_gateway(Some(market_gateway.clone()), cx);
            panel.set_trading_gateways(
                Some(position_gateway.clone()),
                Some(order_gateway.clone()),
                cx,
            );
        });
        self.futures_market.update(cx, |panel, cx| {
            panel.set_trading_gateways(
                Some(position_gateway.clone()),
                Some(order_gateway.clone()),
                cx,
            );
        });
        self.us_stock_token_market.update(cx, |panel, cx| {
            panel.set_gateway(Some(market_gateway.clone()), cx);
            panel.set_trading_gateways(
                Some(position_gateway.clone()),
                Some(order_gateway.clone()),
                cx,
            );
        });
        self.us_stock_token_market.update(cx, |panel, cx| {
            panel.set_exchange_gateway(Some(market_gateway), cx)
        });
        self.positions.update(cx, |panel, cx| {
            panel.set_gateway(Some(position_gateway), cx);
        });
        self.strategies.update(cx, |panel, cx| {
            panel.set_gateway(Some(strategy_gateway), cx)
        });
        self.strategy_templates.update(cx, |panel, cx| {
            panel.set_gateway(Some(strategy_template_gateway), cx)
        });
        cx.notify();
    }

    /// 断开连接并清空各面板数据。
    pub(crate) fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.session_generation = self.session_generation.wrapping_add(1);
        self.session.gateway = None;
        self.session.user = None;
        self.session.status = "尚未连接服务".to_owned();
        self.session.error = false;
        self.market.update(cx, |panel, cx| {
            panel.set_gateway(None, cx);
            panel.set_trading_gateways(None, None, cx);
        });
        self.futures_market.update(cx, |panel, cx| {
            panel.set_gateway(None, cx);
            panel.set_trading_gateways(None, None, cx);
        });
        self.us_stock_token_market.update(cx, |panel, cx| {
            panel.set_gateway(None, cx);
            panel.set_trading_gateways(None, None, cx);
        });
        self.positions
            .update(cx, |panel, cx| panel.set_gateway(None, cx));
        self.strategies
            .update(cx, |panel, cx| panel.set_gateway(None, cx));
        self.strategy_templates
            .update(cx, |panel, cx| panel.set_gateway(None, cx));
        // 退出登录后仍保留公开行情展示，服务地址沿用当前输入值。
        let base_url = self.base_url.read(cx).value().trim().to_owned();
        let base_url = if base_url.is_empty() {
            DEFAULT_BASE_URL
        } else {
            base_url.as_str()
        };
        let public_gateway = public_market_gateway(base_url);
        self.set_network_gateway(public_gateway.clone(), cx);
        self.market.update(cx, |panel, cx| {
            panel.set_exchange_gateway(public_gateway.clone(), cx);
        });
        self.futures_market.update(cx, |panel, cx| {
            panel.set_exchange_gateway(public_gateway.clone(), cx);
        });
        self.us_stock_token_market.update(cx, |panel, cx| {
            panel.set_exchange_gateway(public_gateway, cx);
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::AccountSession;

    #[test]
    fn dialog_only_opens_for_unauthenticated_session() {
        let mut session = AccountSession::new();
        assert!(!session.dialog_visible());
        session.open_login_dialog();
        assert!(session.dialog_visible());
        session.close_login_dialog();
        assert!(!session.dialog_visible());
    }

    #[test]
    fn summary_and_mode_reflect_session_state() {
        let session = AccountSession::new();
        assert_eq!(
            session.summary(),
            (
                "未登录".to_owned(),
                "登录后可管理子账户与连接状态".to_owned()
            )
        );
        assert_eq!(session.mode_label(), "未连接");
        assert!(session.avatar_name().is_none());
    }
}
