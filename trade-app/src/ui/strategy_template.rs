//! 策略模板配置管理面板。
//!
//! 支持分页查看、新增、编辑和删除策略模板；默认参数以 JSON 文本编辑并在提交
//! 前校验为 JSON 对象。

use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use serde_json::Value;
use uuid::Uuid;

use trade_contract::models::strategy_template::{
    CreateStrategyTemplateRequest, StrategyTemplateResponse, UpdateStrategyTemplateRequest,
};

use crate::gateway::StrategyTemplateGateway;
use crate::ui::PanelStatus;
use crate::ui::observation::UiObservationExt as _;
use crate::ui::table::{PaginationState, paginated_table, pagination_controls};

const PAGE_SIZE: u32 = 10;

struct StrategyTemplateRows {
    rows: Vec<StrategyTemplateResponse>,
    owner: WeakEntity<StrategyTemplatePanel>,
}

impl TableDelegate for StrategyTemplateRows {
    fn columns_count(&self, _: &App) -> usize {
        4
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        match col {
            0 => Column::new("name", "模板名称").width(px(180.)),
            1 => Column::new("strategy_type", "类型").width(px(140.)),
            2 => Column::new("updated_at", "更新时间").width(px(220.)),
            _ => Column::new("actions", "操作").width(px(140.)),
        }
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        let template = &self.rows[row];
        match col {
            0 => Some(template.name.clone().into()),
            1 => Some(template.strategy_type.clone().into()),
            2 => Some(template.updated_at.to_rfc3339().into()),
            3 => Some("编辑 / 删除".into()),
            _ => None,
        }
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if col == 3 {
            let template = self.rows[row].clone();
            let id = template.id;
            let edit_owner = self.owner.clone();
            let delete_owner = self.owner.clone();
            return h_flex()
                .gap_1()
                .child(
                    Button::new(("edit-strategy-template", row))
                        .xsmall()
                        .label("编辑")
                        .on_click(cx.listener(
                            move |_, _: &ClickEvent, window: &mut Window, cx| {
                                if let Some(owner) = edit_owner.upgrade() {
                                    let template = template.clone();
                                    owner.update(cx, |panel, cx| {
                                        panel.start_edit(template, window, cx);
                                    });
                                }
                            },
                        )),
                )
                .child(
                    Button::new(("delete-strategy-template", row))
                        .danger()
                        .xsmall()
                        .label("删除")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| {
                            if let Some(owner) = delete_owner.upgrade() {
                                owner
                                    .update(cx, |panel, cx| panel.delete_strategy_template(id, cx));
                            }
                        })),
                )
                .into_any_element();
        }
        self.cell_label(row, col, cx).map_or_else(
            || div().into_any_element(),
            |label| div().child(label).into_any_element(),
        )
    }
}

/// 模板编辑弹窗中的一行默认参数。
struct EditTemplateParamRow {
    key: Entity<InputState>,
    value: Entity<InputState>,
}

/// 策略模板管理视图。
pub struct StrategyTemplatePanel {
    name: Entity<InputState>,
    strategy_type: Entity<InputState>,
    edit_name: Entity<InputState>,
    edit_strategy_type: Entity<InputState>,
    edit_param_rows: Vec<EditTemplateParamRow>,
    gateway: Option<Arc<dyn StrategyTemplateGateway>>,
    table: Entity<TableState<StrategyTemplateRows>>,
    pagination: PaginationState,
    editing: Option<Uuid>,
    status: PanelStatus,
    /// 空态「前往账户管理」动作（由 TradeApp 注入）。
    open_account_action: Option<crate::ui::OpenAccountAction>,
}

impl StrategyTemplatePanel {
    /// 创建策略模板面板及输入框、表格实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("模板名称"));
        let strategy_type =
            cx.new(|cx| InputState::new(window, cx).placeholder("适用类型，如 GRID"));
        let edit_name = cx.new(|cx| InputState::new(window, cx).placeholder("模板名称"));
        let edit_strategy_type =
            cx.new(|cx| InputState::new(window, cx).placeholder("适用类型，如 GRID"));
        let owner = cx.weak_entity();
        let table = cx.new(|cx| {
            let delegate = StrategyTemplateRows {
                rows: Vec::new(),
                owner,
            };
            TableState::new(delegate, window, cx)
        });
        Self {
            name,
            strategy_type,
            edit_name,
            edit_strategy_type,
            edit_param_rows: Vec::new(),
            gateway: None,
            table,
            pagination: PaginationState::new(),
            editing: None,
            status: PanelStatus::Disconnected,
            open_account_action: None,
        }
    }

    /// 注入空态「前往账户管理」动作。
    pub(crate) fn set_open_account_action(&mut self, action: crate::ui::OpenAccountAction) {
        self.open_account_action = Some(action);
    }

    /// 接收根视图注入的网关连接。
    pub fn set_gateway(
        &mut self,
        gateway: Option<Arc<dyn StrategyTemplateGateway>>,
        cx: &mut Context<Self>,
    ) {
        self.gateway = gateway;
        self.pagination.reset();
        self.editing = None;
        self.table.update(cx, |table, cx| {
            table.delegate_mut().rows.clear();
            cx.notify();
        });
        if self.gateway.is_some() {
            self.load_page(1, cx);
        } else {
            self.status = PanelStatus::Disconnected;
            cx.notify();
        }
    }

    fn load_page(&mut self, page: u32, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        self.status = PanelStatus::Loading;
        self.pagination.set_page(page);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.list_strategy_templates(page, PAGE_SIZE) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(page_data) => {
                            panel.pagination.set_total(page_data.total);
                            panel.table.update(cx, |table, cx| {
                                table.delegate_mut().rows = page_data.items;
                                cx.notify();
                            });
                            panel.status = PanelStatus::Ready;
                        }
                        Err(error) => panel.status = PanelStatus::Error(error.to_string()),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn start_edit(
        &mut self,
        template: StrategyTemplateResponse,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 行数据由表格渲染阶段传入，避免在表格更新期间再次读取 TableState 导致 panic。
        self.editing = Some(template.id);
        self.edit_name
            .update(cx, |state, cx| state.set_value(template.name, window, cx));
        self.edit_strategy_type.update(cx, |state, cx| {
            state.set_value(template.strategy_type, window, cx);
        });
        self.edit_param_rows.clear();
        if let Some(parameters) = template.default_parameters.as_object() {
            for (key, value) in parameters {
                let key_text = key.clone();
                let value_text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                let key_input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("参数名")
                        .default_value(key_text)
                });
                let value_input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("参数值")
                        .default_value(value_text)
                });
                self.edit_param_rows.push(EditTemplateParamRow {
                    key: key_input,
                    value: value_input,
                });
            }
        }
        cx.notify();
    }

    fn add_edit_param_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = cx.new(|cx| InputState::new(window, cx).placeholder("参数名"));
        let value = cx.new(|cx| InputState::new(window, cx).placeholder("参数值"));
        self.edit_param_rows
            .push(EditTemplateParamRow { key, value });
        cx.notify();
    }

    fn remove_edit_param_row(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.edit_param_rows.len() {
            self.edit_param_rows.remove(index);
            cx.notify();
        }
    }

    fn close_edit_modal(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let name = self.name.read(cx).value().trim().to_owned();
        let strategy_type = self.strategy_type.read(cx).value().trim().to_owned();

        if name.is_empty() {
            self.status = PanelStatus::Error("模板名称不能为空".to_owned());
            cx.notify();
            return;
        }
        if strategy_type.is_empty() {
            self.status = PanelStatus::Error("适用类型不能为空".to_owned());
            cx.notify();
            return;
        }

        let request = CreateStrategyTemplateRequest {
            name,
            strategy_type,
            default_parameters: Value::Object(serde_json::Map::new()),
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.create_strategy_template(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => panel.load_page(panel.pagination.page(), cx),
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn submit_update(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.editing else {
            return;
        };
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let name = self.edit_name.read(cx).value().trim().to_owned();
        let strategy_type = self.edit_strategy_type.read(cx).value().trim().to_owned();

        let mut parameters = serde_json::Map::new();
        for row in &self.edit_param_rows {
            let key = row.key.read(cx).value().trim().to_owned();
            let value_text = row.value.read(cx).value().trim().to_owned();
            if key.is_empty() && value_text.is_empty() {
                continue;
            }
            if key.is_empty() {
                self.status = PanelStatus::Error("参数名不能为空".to_owned());
                cx.notify();
                return;
            }
            if parameters.contains_key(&key) {
                self.status = PanelStatus::Error(format!("参数名重复：{key}"));
                cx.notify();
                return;
            }
            let value = serde_json::from_str::<Value>(&value_text)
                .unwrap_or_else(|_| Value::String(value_text));
            parameters.insert(key, value);
        }
        let parameters = Value::Object(parameters);

        if name.is_empty() {
            self.status = PanelStatus::Error("模板名称不能为空".to_owned());
            cx.notify();
            return;
        }
        if strategy_type.is_empty() {
            self.status = PanelStatus::Error("适用类型不能为空".to_owned());
            cx.notify();
            return;
        }

        let request = UpdateStrategyTemplateRequest {
            name: Some(name),
            strategy_type: Some(strategy_type),
            default_parameters: Some(parameters),
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.update_strategy_template(id, request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => {
                        panel.editing = None;
                        panel.load_page(panel.pagination.page(), cx);
                    }
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn delete_strategy_template(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.delete_strategy_template(id) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(()) => panel.load_page(panel.pagination.page(), cx),
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn form_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .child(
                div()
                    .w(px(130.))
                    .child(Input::new(&self.name).small().aria_label("模板名称")),
            )
            .child(
                div().w(px(160.)).child(
                    Input::new(&self.strategy_type)
                        .small()
                        .aria_label("适用类型"),
                ),
            )
            .child(
                Button::new("submit-strategy-template")
                    .primary()
                    .small()
                    .label("新建模板")
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        this.submit(cx);
                    })),
            )
    }

    fn template_edit_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.text();
        let status_color = if self.status.is_error() {
            cx.theme().danger_foreground
        } else {
            cx.theme().muted_foreground
        };
        let param_rows: Vec<AnyElement> = self
            .edit_param_rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&row.key).small().aria_label("参数名")),
                    )
                    .child(div().text_sm().child(":"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&row.value).small().aria_label("参数值")),
                    )
                    .child(
                        Button::new(format!("remove-template-param-{index}"))
                            .danger()
                            .xsmall()
                            .label("删除")
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _: &mut Window, cx| {
                                    this.remove_edit_param_row(index, cx);
                                },
                            )),
                    )
                    .into_any_element()
            })
            .collect();
        let mut param_list = v_flex().gap_2().children(param_rows);
        if self.edit_param_rows.is_empty() {
            param_list = param_list.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("暂无参数，点击“新增参数”新增。"),
            );
        }

        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(crate::ui::theme::overlay())
            .child(
                v_flex()
                    .w(px(620.))
                    .gap_3()
                    .p_5()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .child(div().text_lg().child("策略模板编辑"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(
                                "修改模板信息与策略参数；新增或删除参数会同步到该类型的策略实例。",
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("模板名称"),
                            )
                            .child(Input::new(&self.edit_name).small().aria_label("模板名称")),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("适用类型"),
                            )
                            .child(
                                Input::new(&self.edit_strategy_type)
                                    .small()
                                    .aria_label("适用类型"),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("策略参数（参数名 : 参数值）"),
                                    )
                                    .child(
                                        Button::new("add-template-param")
                                            .small()
                                            .label("新增参数")
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, window: &mut Window, cx| {
                                                    this.add_edit_param_row(window, cx);
                                                },
                                            )),
                                    ),
                            )
                            .child(param_list),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().text_color(status_color).child(status))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("cancel-template-edit")
                                            .small()
                                            .label("取消")
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, _: &mut Window, cx| {
                                                    this.close_edit_modal(cx);
                                                },
                                            )),
                                    )
                                    .child(
                                        Button::new("save-template-edit")
                                            .primary()
                                            .small()
                                            .label("保存修改")
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, _: &mut Window, cx| {
                                                    this.submit_update(cx);
                                                },
                                            )),
                                    ),
                            ),
                    ),
            )
    }

    fn pagination_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pagination = self.pagination;
        pagination_controls(
            "strategy-template",
            pagination.page(),
            pagination.total(),
            PAGE_SIZE,
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                if let Some(page) = this.pagination.prev_page() {
                    this.load_page(page, cx);
                }
            }),
            cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                if let Some(page) = this.pagination.next_page(PAGE_SIZE) {
                    this.load_page(page, cx);
                }
            }),
        )
    }
}

impl StrategyTemplatePanel {
    /// 未连接时的结构化空态：图标 + 说明 + 前往账户管理的主操作。
    fn disconnected_empty_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let action = self.open_account_action.clone();
        let open_account = Button::new("strategy-template-open-account")
            .primary()
            .small()
            .label("前往账户管理")
            .on_click(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                if let Some(action) = &action {
                    action(window, cx);
                }
            });
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_2()
            .child(
                Icon::new(gpui_kit::component::IconName::Inbox)
                    .size(px(28.))
                    .text_color(muted),
            )
            .child(div().text_lg().child("尚未连接服务"))
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child("登录并连接服务后即可管理策略模板与默认参数。"),
            )
            .child(open_account)
            .id("strategy-template-empty-state")
            .role(gpui_kit::Role::Group)
            .aria_label("空态：尚未连接服务")
            .aria_value("请先登录并连接服务")
            .observed_ui()
            .into_any_element()
    }
}

impl Render for StrategyTemplatePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.gateway.is_some();
        let status = self.status.text();
        let is_error = self.status.is_error();

        let mut root = v_flex().relative().size_full().px_4().pt_2().pb_4().gap_3();
        if connected {
            let border = cx.theme().border;
            root = root.child(self.form_bar(cx)).child(paginated_table(
                &self.table,
                self.pagination_bar(cx),
                border,
            ));
        } else {
            root = root.child(self.disconnected_empty_state(cx));
        }

        // 未连接时空态已说明状态，避免底部重复展示「尚未连接服务」。
        if connected || is_error {
            root = root.child(
                div()
                    .text_sm()
                    .text_color(if is_error {
                        cx.theme().danger_foreground
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(status),
            );
        }
        if self.editing.is_some() {
            root = root.child(self.template_edit_modal(cx));
        }
        root
    }
}
