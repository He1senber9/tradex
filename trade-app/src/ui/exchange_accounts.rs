//! 账户管理中的交易所子账户列表与登录弹窗。

use std::{collections::BTreeMap, sync::Arc};

use chrono::{DateTime, Utc};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive as _;
use uuid::Uuid;

use trade_contract::models::exchange_account::{
    ExchangeAccountOverviewRequest, ExchangeProfitHistoryRequest, UpdateExchangeProxySettingRequest,
};
use trade_domain::models::exchange_account::{
    ExchangeAccountKind, ExchangeAccountProvider, ExchangeProfitRange,
};

use crate::account_store::{self, ExchangeProvider, SavedExchangeAccount};
use crate::app::TradeApp;
use crate::gateway::MarketGateway;
use crate::proxy_store;
use crate::ui::observation::UiObservationExt as _;

impl TradeApp {
    /// 刷新服务端访问交易所当前使用的出口 IP。
    pub(crate) fn refresh_egress_ip(
        &mut self,
        gateway: std::sync::Arc<dyn MarketGateway>,
        cx: &mut Context<Self>,
    ) {
        self.egress_ip_generation = self.egress_ip_generation.wrapping_add(1);
        let generation = self.egress_ip_generation;
        self.egress_ip_loading = true;
        self.egress_ip_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.exchange_egress_ip() })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |app, cx| {
                    if app.egress_ip_generation != generation {
                        return;
                    }
                    app.egress_ip_loading = false;
                    match result {
                        Ok(response) => {
                            app.egress_ip = Some(response.ip);
                            app.egress_ip_error = None;
                        }
                        Err(error) => {
                            app.egress_ip_error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 切换交易所请求代理开关并立即保存生效。
    pub(crate) fn toggle_exchange_proxy(&mut self, cx: &mut Context<Self>) {
        let previous = self.exchange_proxy_enabled;
        self.exchange_proxy_enabled = !previous;
        self.save_exchange_proxy_setting_with_revert(Some(previous), cx);
    }

    /// 保存输入框中的代理地址与当前开关状态。
    pub(crate) fn save_exchange_proxy_setting(&mut self, cx: &mut Context<Self>) {
        self.save_exchange_proxy_setting_with_revert(None, cx);
    }

    /// 连接成功后把本地代理配置同步到服务端。
    pub(crate) fn sync_exchange_proxy_setting(&mut self, cx: &mut Context<Self>) {
        self.save_exchange_proxy_setting_with_revert(None, cx);
    }

    fn save_exchange_proxy_setting_with_revert(
        &mut self,
        revert_enabled: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let proxy_url = self.exchange_proxy_url.read(cx).value().trim().to_owned();
        let enabled = self.exchange_proxy_enabled;
        let local = proxy_store::SavedProxySetting {
            enabled,
            proxy_url: proxy_url.clone(),
        };
        if let Err(error) = proxy_store::save(&local) {
            if let Some(previous) = revert_enabled {
                self.exchange_proxy_enabled = previous;
            }
            self.exchange_proxy_error = Some(format!("保存本地代理配置失败：{error}"));
            cx.notify();
            return;
        }
        let Some(gateway) = self.session.gateway() else {
            self.exchange_proxy_error = Some("请先连接服务后再保存代理配置".to_owned());
            cx.notify();
            return;
        };
        self.exchange_proxy_saving = true;
        self.exchange_proxy_error = None;
        cx.notify();
        let request = UpdateExchangeProxySettingRequest { enabled, proxy_url };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.update_exchange_proxy_setting(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |app, cx| {
                    app.exchange_proxy_saving = false;
                    match result {
                        Ok(setting) => {
                            app.exchange_proxy_enabled = setting.enabled;
                            app.exchange_proxy_error = None;
                            if let Some(gateway) = app.session.gateway() {
                                let market_gateway: Arc<dyn MarketGateway> = gateway;
                                app.refresh_egress_ip(market_gateway, cx);
                            }
                        }
                        Err(error) => {
                            if let Some(previous) = revert_enabled {
                                app.exchange_proxy_enabled = previous;
                            }
                            app.exchange_proxy_error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 打开指定交易所的子账户登录弹窗。
    pub(crate) fn open_exchange_dialog(
        &mut self,
        provider: ExchangeProvider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session.close_login_dialog();
        self.exchange_dialog = Some(provider);
        self.exchange_account_kind = ExchangeAccountKind::Spot;
        self.exchange_dialog_error = None;
        for input in [
            &self.exchange_account_name,
            &self.exchange_api_key,
            &self.exchange_api_secret,
            &self.exchange_passphrase,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        cx.notify();
    }

    /// 关闭交易所子账户登录弹窗。
    pub(crate) fn close_exchange_dialog(&mut self, cx: &mut Context<Self>) {
        self.exchange_dialog = None;
        self.exchange_dialog_error = None;
        cx.notify();
    }

    /// 校验并添加一个交易所子账户到账户列表。
    pub(crate) fn submit_exchange_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(provider) = self.exchange_dialog else {
            return;
        };
        let mut account_name = self
            .exchange_account_name
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let api_key = self.exchange_api_key.read(cx).value().trim().to_owned();
        let api_secret = self.exchange_api_secret.read(cx).value().trim().to_owned();
        let passphrase = self.exchange_passphrase.read(cx).value().trim().to_owned();
        if account_name.is_empty() {
            account_name = provider.default_name().to_owned();
        }
        if api_key.is_empty() {
            self.exchange_dialog_error = Some("API Key 不能为空".to_owned());
            cx.notify();
            return;
        }
        if api_secret.is_empty() {
            self.exchange_dialog_error = Some("API Secret 不能为空".to_owned());
            cx.notify();
            return;
        }
        if provider == ExchangeProvider::Okx && passphrase.is_empty() {
            self.exchange_dialog_error = Some("OKX 子账户需要填写 Passphrase".to_owned());
            cx.notify();
            return;
        }
        if self
            .exchange_accounts
            .iter()
            .any(|account| account.provider == provider && account.api_key == api_key)
        {
            self.exchange_dialog_error = Some("该 API Key 已存在于账户列表中".to_owned());
            cx.notify();
            return;
        }
        let new_id = Uuid::new_v4();
        self.exchange_accounts.push(SavedExchangeAccount {
            id: new_id,
            provider,
            account_kind: self.exchange_account_kind,
            account_name,
            api_key,
            api_secret,
            passphrase,
        });
        if let Err(error) = account_store::save(&self.exchange_accounts) {
            self.exchange_dialog_error = Some(format!("保存账户列表失败：{error}"));
            cx.notify();
            return;
        }
        self.exchange_dialog = None;
        self.exchange_dialog_error = None;
        for input in [
            &self.exchange_account_name,
            &self.exchange_api_key,
            &self.exchange_api_secret,
            &self.exchange_passphrase,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.start_exchange_overview(new_id, cx);
        let range = self.profit_history_range;
        self.start_profit_history(new_id, range, cx);
        if range != ExchangeProfitRange::Day {
            self.start_today_profit(new_id, cx);
        }
        cx.notify();
    }

    /// 从账户列表移除一个交易所子账户。
    pub(crate) fn remove_exchange_account(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.exchange_accounts.retain(|account| account.id != id);
        self.exchange_overviews.remove(&id);
        self.exchange_overview_errors.remove(&id);
        self.exchange_overview_loading.remove(&id);
        self.profit_histories.remove(&id);
        self.profit_history_errors.remove(&id);
        self.profit_history_loading.remove(&id);
        self.today_profits.remove(&id);
        if self.selected_exchange_account == Some(id) {
            self.selected_exchange_account = None;
        }
        if let Err(error) = account_store::save(&self.exchange_accounts) {
            eprintln!("保存账户列表失败：{error}");
        }
        cx.notify();
    }

    /// 点击子账户后查询该账户的手续费率与收益概览。
    pub(crate) fn select_exchange_account(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.selected_exchange_account = Some(id);
        self.start_exchange_overview(id, cx);
        cx.notify();
    }

    /// 自动刷新所有子账户的手续费率与收益概览，用于账户总收益图。
    pub(crate) fn refresh_all_exchange_overviews(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<Uuid> = self
            .exchange_accounts
            .iter()
            .map(|account| account.id)
            .collect();
        for id in ids {
            self.start_exchange_overview(id, cx);
        }
    }

    fn start_exchange_overview(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(account) = self
            .exchange_accounts
            .iter()
            .find(|account| account.id == id)
            .cloned()
        else {
            return;
        };
        self.exchange_overview_errors.remove(&id);
        let Some(gateway) = self.session.gateway() else {
            self.exchange_overview_errors
                .insert(id, "请先连接服务后再查询子账户数据".to_owned());
            cx.notify();
            return;
        };
        self.exchange_overview_loading.insert(id);
        cx.notify();
        let request = ExchangeAccountOverviewRequest {
            exchange: match account.provider {
                ExchangeProvider::Binance => ExchangeAccountProvider::Binance,
                ExchangeProvider::Okx => ExchangeAccountProvider::Okx,
            },
            account_kind: resolved_account_kind(account.provider, account.account_kind),
            api_key: account.api_key,
            api_secret: account.api_secret,
            passphrase: account.passphrase,
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.exchange_account_overview(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |app, cx| {
                    app.exchange_overview_loading.remove(&id);
                    match result {
                        Ok(overview) => {
                            app.exchange_overviews.insert(id, overview);
                            app.exchange_overview_errors.remove(&id);
                        }
                        Err(error) => {
                            app.exchange_overviews.remove(&id);
                            app.exchange_overview_errors.insert(id, error.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn exchange_overview_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(account) = self.selected_exchange_account.and_then(|id| {
            self.exchange_accounts
                .iter()
                .find(|account| account.id == id)
        }) else {
            return div().into_any_element();
        };
        let title = format!(
            "{}{} · {}",
            account.provider.account_type_label(),
            display_account_kind(account.provider, account.account_kind),
            account.account_name
        );
        let mut card = v_flex()
            .w_full()
            .gap_3()
            .p_4()
            .border_1()
            .rounded_md()
            .border_color(cx.theme().border)
            .child(div().text_lg().child(title));
        if self.exchange_overview_loading.contains(&account.id) {
            card = card.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("正在获取账户手续费率与收益数据..."),
            );
        } else if let Some(error) = self.exchange_overview_errors.get(&account.id) {
            card = card.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger_foreground)
                    .child(error.clone()),
            );
        } else if let Some(overview) = self.exchange_overviews.get(&account.id) {
            card = card
                .child(
                    h_flex()
                        .w_full()
                        .gap_6()
                        .items_center()
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("手续费率"),
                                )
                                .child(
                                    h_flex()
                                        .gap_3()
                                        .child(format!(
                                            "Maker {}",
                                            format_fee_rate(overview.maker_fee_rate)
                                        ))
                                        .child(format!(
                                            "Taker {}",
                                            format_fee_rate(overview.taker_fee_rate)
                                        )),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("账户收益数据"),
                                )
                                .child(
                                    h_flex()
                                        .gap_3()
                                        .child(format!(
                                            "总权益 {}",
                                            format_amount(overview.total_equity)
                                        ))
                                        .child(format!(
                                            "可用余额 {}",
                                            format_amount(overview.available_balance)
                                        ))
                                        .child(format!(
                                            "未实现盈亏 {}",
                                            format_amount(overview.unrealized_pnl)
                                        )),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "更新时间：{} UTC",
                            overview.updated_at.format("%Y-%m-%d %H:%M:%S")
                        )),
                );
        }
        card.into_any_element()
    }

    /// 切换收益波动时间范围并重新加载全部子账户历史。
    pub(crate) fn set_profit_range(&mut self, range: ExchangeProfitRange, cx: &mut Context<Self>) {
        if self.profit_history_range == range {
            return;
        }
        self.profit_history_range = range;
        self.profit_histories.clear();
        self.profit_history_errors.clear();
        self.profit_history_loading.clear();
        self.profit_chart_hover = None;
        self.refresh_all_profit_histories(cx);
        let missing_today = self
            .exchange_accounts
            .iter()
            .any(|account| !self.today_profits.contains_key(&account.id));
        if range != ExchangeProfitRange::Day && missing_today {
            self.refresh_all_today_profits(cx);
        }
        cx.notify();
    }

    /// 刷新全部子账户在当前时间范围内的收益波动历史。
    pub(crate) fn refresh_all_profit_histories(&mut self, cx: &mut Context<Self>) {
        let range = self.profit_history_range;
        let ids: Vec<Uuid> = self
            .exchange_accounts
            .iter()
            .map(|account| account.id)
            .collect();
        for id in ids {
            self.start_profit_history(id, range, cx);
        }
    }

    fn start_profit_history(
        &mut self,
        id: Uuid,
        range: ExchangeProfitRange,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self
            .exchange_accounts
            .iter()
            .find(|account| account.id == id)
            .cloned()
        else {
            return;
        };
        self.profit_history_errors.remove(&id);
        let Some(gateway) = self.session.gateway() else {
            self.profit_history_errors
                .insert(id, "请先连接服务后再查询收益历史".to_owned());
            cx.notify();
            return;
        };
        self.profit_history_loading.insert(id);
        cx.notify();
        let request = ExchangeProfitHistoryRequest {
            account_id: Some(id),
            exchange: match account.provider {
                ExchangeProvider::Binance => ExchangeAccountProvider::Binance,
                ExchangeProvider::Okx => ExchangeAccountProvider::Okx,
            },
            account_kind: resolved_account_kind(account.provider, account.account_kind),
            api_key: account.api_key,
            api_secret: account.api_secret,
            passphrase: account.passphrase,
            range,
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.exchange_account_profit_history(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |app, cx| {
                    if app.profit_history_range != range {
                        return;
                    }
                    app.profit_history_loading.remove(&id);
                    match result {
                        Ok(history) => {
                            if history.range == ExchangeProfitRange::Day {
                                app.today_profits.insert(id, history.total_profit);
                            }
                            app.profit_histories.insert(id, history);
                            app.profit_history_errors.remove(&id);
                        }
                        Err(error) => {
                            app.profit_histories.remove(&id);
                            app.profit_history_errors.insert(id, error.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 刷新全部子账户今日收益。
    pub(crate) fn refresh_all_today_profits(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<Uuid> = self
            .exchange_accounts
            .iter()
            .map(|account| account.id)
            .collect();
        for id in ids {
            self.start_today_profit(id, cx);
        }
    }

    fn start_today_profit(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(account) = self
            .exchange_accounts
            .iter()
            .find(|account| account.id == id)
            .cloned()
        else {
            return;
        };
        let Some(gateway) = self.session.gateway() else {
            return;
        };
        let request = ExchangeProfitHistoryRequest {
            account_id: Some(id),
            exchange: match account.provider {
                ExchangeProvider::Binance => ExchangeAccountProvider::Binance,
                ExchangeProvider::Okx => ExchangeAccountProvider::Okx,
            },
            account_kind: resolved_account_kind(account.provider, account.account_kind),
            api_key: account.api_key,
            api_secret: account.api_secret,
            passphrase: account.passphrase,
            range: ExchangeProfitRange::Day,
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.exchange_account_profit_history(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |app, cx| {
                    if let Ok(history) = result {
                        app.today_profits.insert(id, history.total_profit);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn aggregated_profit_points(&self) -> Vec<(DateTime<Utc>, Decimal)> {
        let mut merged: BTreeMap<DateTime<Utc>, Decimal> = BTreeMap::new();
        for history in self.profit_histories.values() {
            if history.range != self.profit_history_range {
                continue;
            }
            for point in &history.points {
                *merged.entry(point.timestamp).or_insert(Decimal::ZERO) += point.profit;
            }
        }
        merged.into_iter().collect()
    }

    /// 参考 OKX 布局的账户总资产估值卡片：总资产估值、今日收益、估值走势图。
    pub(crate) fn profit_chart_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let total_accounts = self.exchange_accounts.len();
        let loaded_count = self
            .exchange_accounts
            .iter()
            .filter(|account| self.profit_histories.contains_key(&account.id))
            .count();
        let points = self.aggregated_profit_points();
        let total_assets: Decimal = self
            .exchange_accounts
            .iter()
            .filter_map(|account| self.exchange_overviews.get(&account.id))
            .map(|overview| overview.total_equity)
            .sum();
        let today_profit = if self.today_profits.is_empty() {
            None
        } else {
            Some(self.today_profits.values().copied().sum::<Decimal>())
        };
        let total_profit = points.last().map_or(Decimal::ZERO, |(_, profit)| *profit);
        let range = self.profit_history_range;
        let chart_entries: Vec<(DateTime<Utc>, Decimal)> = points.clone();
        let display_values: Vec<Decimal> =
            chart_entries.iter().map(|(_, profit)| *profit).collect();
        let max_value = display_values
            .iter()
            .copied()
            .max()
            .unwrap_or(Decimal::ZERO);
        let min_value = display_values
            .iter()
            .copied()
            .min()
            .unwrap_or(Decimal::ZERO);
        let profit_color = if total_profit.is_sign_negative() {
            cx.theme().chart_bearish
        } else {
            cx.theme().chart_bullish
        };
        // 无今日收益数据时使用中性次要文字色，避免空值被误读为盈利。
        let today_color = match today_profit {
            Some(value) if value.is_sign_negative() => cx.theme().chart_bearish,
            Some(_) => cx.theme().chart_bullish,
            None => cx.theme().muted_foreground,
        };
        let today_text = match today_profit {
            Some(value) => {
                let sign = if value.is_sign_negative() { "-" } else { "+" };
                let previous = total_assets - value;
                let pct = if previous.is_zero() {
                    Decimal::ZERO
                } else {
                    (value / previous * Decimal::from(100)).round_dp(2)
                };
                format!(
                    "今日收益 {sign}${}（{}%）",
                    format_amount(value.abs()),
                    format_amount(pct)
                )
            }
            None => "今日收益 —".to_owned(),
        };
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;

        let range_button =
            |target: ExchangeProfitRange, label: &'static str, cx: &mut Context<Self>| {
                let active = self.profit_history_range == target;
                let mut button = Button::new(format!("profit-range-{label}"))
                    .small()
                    .label(label);
                button = if active {
                    button.secondary()
                } else {
                    button.ghost()
                };
                button.on_click(
                    cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                        this.set_profit_range(target, cx);
                    }),
                )
            };
        let day_button = range_button(ExchangeProfitRange::Day, "1日", cx);
        let week_button = range_button(ExchangeProfitRange::Week, "1周", cx);
        let month_button = range_button(ExchangeProfitRange::Month, "1月", cx);
        let half_year_button = range_button(ExchangeProfitRange::HalfYear, "半年", cx);
        let year_button = range_button(ExchangeProfitRange::Year, "1年", cx);

        let hover_text = self
            .profit_chart_hover
            .and_then(|index| {
                chart_entries.get(index).map(|(timestamp, profit)| {
                    format!(
                        "{}  累计收益 {}",
                        format_profit_timestamp(*timestamp, range),
                        format_signed_amount(*profit)
                    )
                })
            })
            .unwrap_or_else(|| "累计收益走势 · 悬停查看具体时间点数值".to_owned());

        let total_assets_text = if self.exchange_overviews.is_empty() {
            "—".to_owned()
        } else {
            format_amount(total_assets)
        };
        let empty_hint = total_accounts == 0;
        // 概览卡在 960×760 首屏内为一屏布局服务：横向排布资产与今日收益，压缩纵向占用。
        let mut card = v_flex()
            .w_full()
            .gap_1()
            .p_3()
            .border_1()
            .rounded_md()
            .border_color(border)
            .child(
                h_flex()
                    .w_full()
                    .items_end()
                    .justify_between()
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(div().text_xs().text_color(muted).child("总资产估值"))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_end()
                                    .child(div().text_xl().child(total_assets_text.clone()))
                                    .child(div().text_sm().text_color(muted).child("USD")),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(today_color)
                            .child(today_text.clone()),
                    ),
            )
            // 资产概览卡进入可访问元素树，参与越界/重叠/网格机检。
            .id("account-profit-card")
            .role(gpui_kit::Role::Group)
            .aria_label("总资产估值")
            .aria_value(format!("{total_assets_text} USD {today_text}"))
            .observed_ui();
        if empty_hint {
            return card
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("暂无交易所子账户，请先登录币安 / OKX 子账户。"),
                )
                .into_any_element();
        }
        if chart_entries.is_empty() {
            if let Some(error) = self.profit_history_errors.values().next() {
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger_foreground)
                        .child(error.clone()),
                );
            } else if self.profit_history_loading.is_empty() {
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("暂无收益波动数据。"),
                );
            } else {
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("正在加载子账户收益波动数据..."),
                );
            }
        } else {
            let values: Vec<f32> = display_values
                .iter()
                .map(|value| value.to_f32().unwrap_or_default())
                .collect();
            let chart_values = values.clone();
            let plot_slot = self.profit_chart_plot.clone();
            let hover = self.profit_chart_hover;
            card = card
                .child(div().text_xs().text_color(muted).child(hover_text))
                .child(
                    div()
                        .relative()
                        .h(px(210.))
                        .w_full()
                        .on_mouse_move(cx.listener(
                            |this, event: &MouseMoveEvent, _: &mut Window, cx| {
                                let points = this.aggregated_profit_points();
                                if points.is_empty() {
                                    return;
                                }
                                let (left, width) = this.profit_chart_plot.get();
                                let x = event.position.x.as_f32();
                                if width <= 0.0 || x < left || x > left + width {
                                    if this.profit_chart_hover.take().is_some() {
                                        cx.notify();
                                    }
                                    return;
                                }
                                let ratio = (x - left) / width;
                                let index = ((ratio * points.len() as f32).floor() as usize)
                                    .min(points.len() - 1);
                                if this.profit_chart_hover != Some(index) {
                                    this.profit_chart_hover = Some(index);
                                    cx.notify();
                                }
                            },
                        ))
                        .on_mouse_exit(cx.listener(
                            |this, _: &MouseExitEvent, _: &mut Window, cx| {
                                if this.profit_chart_hover.take().is_some() {
                                    cx.notify();
                                }
                            },
                        ))
                        .child(
                            div()
                                .absolute()
                                .top(px(2.))
                                .left(px(2.))
                                .text_xs()
                                .text_color(muted)
                                .child(format_signed_amount(max_value)),
                        )
                        .child({
                            if max_value == min_value {
                                div().into_any_element()
                            } else {
                                div()
                                    .absolute()
                                    .bottom(px(2.))
                                    .left(px(2.))
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format_signed_amount(min_value))
                                    .into_any_element()
                            }
                        })
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    plot_slot.set((
                                        bounds.origin.x.as_f32(),
                                        bounds.size.width.as_f32(),
                                    ));
                                },
                                move |bounds, (), window, _| {
                                    paint_profit_curve(
                                        &bounds,
                                        &chart_values,
                                        border,
                                        profit_color,
                                        hover,
                                        window,
                                    );
                                },
                            )
                            .size_full(),
                        ),
                );
            let first = chart_entries
                .first()
                .map(|(ts, _)| format_profit_timestamp(*ts, range));
            let middle = chart_entries
                .get(chart_entries.len() / 2)
                .map(|(ts, _)| format_profit_timestamp(*ts, range));
            let last = chart_entries
                .last()
                .map(|(ts, _)| format_profit_timestamp(*ts, range));
            card = card.child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .text_xs()
                    .text_color(muted)
                    .children(first)
                    .children(middle)
                    .children(last),
            );
        }
        card = card.child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(day_button)
                        .child(week_button)
                        .child(month_button)
                        .child(half_year_button)
                        .child(year_button),
                )
                .child(div().text_xs().text_color(muted).child(format!(
                    "区间收益 {} · 已加载 {loaded_count}/{total_accounts}",
                    format_amount(total_profit)
                ))),
        );
        if loaded_count > 0 && !self.profit_history_errors.is_empty() {
            let failed = self.profit_history_errors.len();
            card = card.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger_foreground)
                    .child(format!("另有 {failed} 个子账户收益历史获取失败")),
            );
        }
        card.into_any_element()
    }

    pub(crate) fn exchange_login_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(provider) = self.exchange_dialog else {
            return div().into_any_element();
        };
        let title = format!("登录{}子账户", provider.label());
        let mut card = v_flex()
            .w(px(480.))
            .gap_3()
            .p_5()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                div()
                    .id("exchange-dialog-title")
                    .role(gpui_kit::Role::Label)
                    .aria_label(title.clone())
                    .text_lg()
                    .child(title)
                    .observed_ui(),
            )
            .child(
                div()
                    .id("exchange-dialog-description")
                    .role(gpui_kit::Role::Label)
                    .aria_label("填写子账户 API 凭证后加入账户列表。")
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("填写子账户 API 凭证后加入账户列表。")
                    .observed_ui(),
            );
        if provider == ExchangeProvider::Binance {
            let kind_button = |kind: ExchangeAccountKind,
                               label: &'static str,
                               cx: &mut Context<Self>| {
                let mut button = Button::new(format!("exchange-account-kind-{}", kind.as_str()))
                    .small()
                    .label(label);
                button = if self.exchange_account_kind == kind {
                    button.primary()
                } else {
                    button.ghost()
                };
                button.on_click(
                    cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                        this.exchange_account_kind = kind;
                        cx.notify();
                    }),
                )
            };
            card = card.child(
                v_flex()
                    .gap_1()
                    .child(exchange_dialog_label(
                        "exchange-dialog-account-kind-label",
                        "账户类型",
                        cx,
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(kind_button(ExchangeAccountKind::Spot, "现货", cx))
                            .child(kind_button(ExchangeAccountKind::Futures, "合约", cx)),
                    ),
            );
        }
        card = card
            .child(
                v_flex()
                    .gap_1()
                    .child(exchange_dialog_label(
                        "exchange-dialog-account-name-label",
                        "子账户名称",
                        cx,
                    ))
                    .child(
                        Input::new(&self.exchange_account_name)
                            .small()
                            .aria_label("子账户名称"),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(exchange_dialog_label(
                        "exchange-dialog-api-key-label",
                        "API Key",
                        cx,
                    ))
                    .child(
                        Input::new(&self.exchange_api_key)
                            .small()
                            .aria_label("API Key"),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(exchange_dialog_label(
                        "exchange-dialog-api-secret-label",
                        "API Secret",
                        cx,
                    ))
                    .child(
                        Input::new(&self.exchange_api_secret)
                            .small()
                            .aria_label("API Secret"),
                    ),
            );
        if provider == ExchangeProvider::Okx {
            card = card.child(
                v_flex()
                    .gap_1()
                    .child(exchange_dialog_label(
                        "exchange-dialog-passphrase-label",
                        "Passphrase",
                        cx,
                    ))
                    .child(
                        Input::new(&self.exchange_passphrase)
                            .small()
                            .aria_label("Passphrase"),
                    ),
            );
        }
        if let Some(error) = &self.exchange_dialog_error {
            card = card.child(
                div()
                    .id("exchange-dialog-error")
                    .role(gpui_kit::Role::Label)
                    .aria_label(error.clone())
                    .text_sm()
                    .text_color(cx.theme().danger_foreground)
                    .child(error.clone())
                    .observed_ui(),
            );
        }
        card = card.child(
            h_flex()
                .w_full()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("cancel-exchange-login")
                        .small()
                        .label("取消")
                        .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                            this.close_exchange_dialog(cx);
                        })),
                )
                .child(
                    Button::new("submit-exchange-login")
                        .primary()
                        .small()
                        .label("登录")
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, window: &mut Window, cx| {
                                this.submit_exchange_account(window, cx);
                            }),
                        ),
                ),
        );
        div()
            .id("exchange-dialog-overlay")
            .role(gpui_kit::Role::Dialog)
            .aria_label("添加交易所子账户")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(crate::ui::theme::overlay())
            .child(card)
            .observed_ui()
            .into_any_element()
    }

    /// 账户列表卡片：平台账户与交易所子账户。
    pub(crate) fn exchange_account_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (platform_name, platform_desc) = self.account_summary();
        let platform_status = if self.session.is_connected() {
            "已登录"
        } else {
            "未登录"
        };
        let mut rows: Vec<AnyElement> = vec![account_row(
            "平台账户".to_owned(),
            platform_name,
            "—".to_owned(),
            platform_status.to_owned(),
            None,
            cx,
        )];
        for account in &self.exchange_accounts {
            let id = account.id;
            let selected = self.selected_exchange_account == Some(id);
            let account_type = format!(
                "{}{}",
                account.provider.account_type_label(),
                display_account_kind(account.provider, account.account_kind)
            );
            let row = exchange_account_row(
                id,
                account_type,
                account.account_name.clone(),
                mask_api_key(&account.api_key),
                if selected { "已选中" } else { "已保存" }.to_owned(),
                cx,
            );
            let row = row
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                        this.select_exchange_account(id, cx);
                    }),
                )
                .child(
                    div().w(px(70.)).flex_none().occlude().child(
                        Button::new(format!("remove-exchange-account-{id}"))
                            .danger()
                            .xsmall()
                            .label("退出")
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _: &mut Window, cx| {
                                    this.remove_exchange_account(id, cx);
                                },
                            )),
                    ),
                );
            rows.push(row.into_any_element());
        }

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
                    .child(div().text_lg().child("账户列表"))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("login-binance-subaccount")
                                    .small()
                                    .label("登录币安子账户")
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, window: &mut Window, cx| {
                                            this.open_exchange_dialog(
                                                ExchangeProvider::Binance,
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                            )
                            .child(
                                Button::new("login-okx-subaccount")
                                    .small()
                                    .label("登录 OKX 子账户")
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, window: &mut Window, cx| {
                                            this.open_exchange_dialog(
                                                ExchangeProvider::Okx,
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(div().w(px(130.)).flex_none().child("账户类型"))
                    .child(div().flex_1().min_w_0().child("账户名称"))
                    .child(div().w(px(160.)).flex_none().child("API Key"))
                    .child(div().w(px(80.)).flex_none().child("状态"))
                    .child(div().w(px(70.)).flex_none().child("操作")),
            )
            .child(div().h(px(1.)).w_full().bg(cx.theme().border))
            .children(rows);
        if self.exchange_accounts.is_empty() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("平台：{platform_desc}")),
            );
        }
        v_flex()
            .w_full()
            .gap_3()
            .child(card)
            .child(self.exchange_overview_section(cx))
    }
}

fn exchange_dialog_label(id: &'static str, label: &'static str, cx: &App) -> impl IntoElement {
    div()
        .id(id)
        .role(gpui_kit::Role::Label)
        .aria_label(label)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(label)
        .observed_ui()
}

fn account_row(
    account_type: String,
    name: String,
    api_key: String,
    status: String,
    action: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    h_flex()
        .w_full()
        .gap_3()
        .items_center()
        .h(px(32.))
        .border_b_1()
        .border_color(cx.theme().border)
        .child(div().w(px(130.)).flex_none().text_sm().child(account_type))
        .child(div().flex_1().min_w_0().text_sm().child(name))
        .child(div().w(px(160.)).flex_none().text_xs().child(api_key))
        .child(div().w(px(80.)).flex_none().text_xs().child(status))
        .child(div().w(px(70.)).flex_none().children(action))
        .into_any_element()
}

fn resolved_account_kind(
    provider: ExchangeProvider,
    account_kind: ExchangeAccountKind,
) -> Option<ExchangeAccountKind> {
    match provider {
        ExchangeProvider::Binance => Some(account_kind),
        ExchangeProvider::Okx => None,
    }
}

fn display_account_kind(provider: ExchangeProvider, account_kind: ExchangeAccountKind) -> String {
    match provider {
        ExchangeProvider::Binance => format!("（{}）", account_kind.label()),
        ExchangeProvider::Okx => String::new(),
    }
}

fn mask_api_key(api_key: &str) -> String {
    let chars: Vec<char> = api_key.chars().collect();
    if chars.len() <= 8 {
        return "••••".to_owned();
    }
    let prefix: String = chars.iter().take(4).collect();
    let suffix: String = chars.iter().skip(chars.len() - 4).collect();
    format!("{prefix}••••{suffix}")
}

fn exchange_account_row(
    id: Uuid,
    account_type: String,
    name: String,
    api_key: String,
    status: String,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    h_flex()
        .id(format!("exchange-account-row-{id}"))
        .w_full()
        .gap_3()
        .items_center()
        .h(px(32.))
        .border_b_1()
        .border_color(cx.theme().border)
        .child(div().w(px(130.)).flex_none().text_sm().child(account_type))
        .child(div().flex_1().min_w_0().text_sm().child(name))
        .child(div().w(px(160.)).flex_none().text_xs().child(api_key))
        .child(div().w(px(80.)).flex_none().text_xs().child(status))
}

fn format_amount(value: Decimal) -> String {
    let rounded = value.round_dp(2);
    let negative = rounded.is_sign_negative();
    let text = format!("{:.2}", rounded.abs());
    let (integer, fraction) = text.split_once('.').unwrap_or((text.as_str(), "00"));
    let mut grouped = String::new();
    for (index, ch) in integer.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let integer: String = grouped.chars().rev().collect();
    if negative {
        format!("-{integer}.{fraction}")
    } else {
        format!("{integer}.{fraction}")
    }
}

fn format_signed_amount(value: Decimal) -> String {
    if value > Decimal::ZERO {
        format!("+{}", format_amount(value))
    } else {
        format_amount(value)
    }
}

fn format_fee_rate(rate: Decimal) -> String {
    let percent = rate * Decimal::from(100);
    format!("{:.2}%", percent.round_dp(2))
}

fn format_profit_timestamp(timestamp: DateTime<Utc>, range: ExchangeProfitRange) -> String {
    match range {
        ExchangeProfitRange::Day => timestamp.format("%H:%M").to_string(),
        ExchangeProfitRange::Week | ExchangeProfitRange::Month => {
            timestamp.format("%m-%d").to_string()
        }
        ExchangeProfitRange::HalfYear | ExchangeProfitRange::Year => {
            timestamp.format("%Y-%m").to_string()
        }
    }
}

fn x_of_flat(left: f32, width: f32, count: usize, index: usize) -> f32 {
    if count <= 1 {
        left + width / 2.0
    } else {
        left + index as f32 / (count - 1) as f32 * width
    }
}

fn paint_profit_curve(
    bounds: &Bounds<Pixels>,
    values: &[f32],
    border: Hsla,
    color: Hsla,
    hover: Option<usize>,
    window: &mut Window,
) {
    if values.is_empty() {
        return;
    }
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let min_value = values.iter().copied().fold(f32::MAX, f32::min);
    let max_value = values.iter().copied().fold(f32::MIN, f32::max);
    let raw_span = max_value - min_value;
    let flat = raw_span.abs() < 1e-4;
    if flat {
        let center_y = top + height / 2.0;
        let mut builder = PathBuilder::stroke(px(1.4));
        builder.move_to(point(px(left), px(center_y)));
        builder.line_to(point(px(left + width), px(center_y)));
        if let Ok(path) = builder.build() {
            window.paint_path(path, border);
        }
        if let Some(index) = hover
            && index < values.len()
        {
            let x = x_of_flat(left, width, values.len(), index);
            window.paint_quad(fill(
                Bounds {
                    origin: point(px(x - 0.5), px(top)),
                    size: size(px(1.0), px(height)),
                },
                border,
            ));
            window.paint_quad(fill(
                Bounds {
                    origin: point(px(x - 3.0), px(center_y - 3.0)),
                    size: size(px(6.0), px(6.0)),
                },
                color,
            ));
        }
        return;
    }
    let pad = raw_span * 0.12;
    let min_value = min_value - pad;
    let max_value = max_value + pad;
    let span = (max_value - min_value).max(1e-6);
    let y_of = |value: f32| top + (max_value - value) / span * (height - 8.0) + 4.0;
    let x_of = |index: usize| {
        if values.len() <= 1 {
            left + width / 2.0
        } else {
            left + index as f32 / (values.len() - 1) as f32 * width
        }
    };
    let mut fill_color = color;
    fill_color.a = 0.12;
    if values.len() >= 2 && width >= 2.0 {
        let columns = width.floor() as usize;
        for column in 0..columns {
            let ratio = column as f32 / (columns.saturating_sub(1).max(1)) as f32;
            let position = ratio * (values.len() - 1) as f32;
            let index = position.floor() as usize;
            let next = (index + 1).min(values.len() - 1);
            let fraction = position - index as f32;
            let value = values[index] * (1.0 - fraction) + values[next] * fraction;
            let y = y_of(value);
            let x = left + column as f32;
            window.paint_quad(fill(
                Bounds {
                    origin: point(px(x), px(y)),
                    size: size(px(1.0), px((top + height - y).max(1.0))),
                },
                fill_color,
            ));
        }
    }
    if values.len() >= 2 {
        let mut builder = PathBuilder::stroke(px(1.8));
        for (index, value) in values.iter().enumerate() {
            let point = point(px(x_of(index)), px(y_of(*value)));
            if index == 0 {
                builder.move_to(point);
            } else {
                builder.line_to(point);
            }
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    } else if let Some(value) = values.first() {
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x_of(0) - 2.0), px(y_of(*value) - 2.0)),
                size: size(px(4.0), px(4.0)),
            },
            color,
        ));
    }
    if let Some(index) = hover
        && index < values.len()
    {
        let x = x_of(index);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x - 0.5), px(top)),
                size: size(px(1.0), px(height)),
            },
            border,
        ));
        let y = y_of(values[index]);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x - 3.0), px(y - 3.0)),
                size: size(px(6.0), px(6.0)),
            },
            color,
        ));
    }
}
