//! 用户信息管理面板。
//!
//! 面板组合新建表单和用户分页表格，网关连接由根视图共享注入。表格数据来自
//! [`Gateway`]，所有网络调用都通过 [`Context::spawn`] 放到后台执行器，完成后
//! 回到 UI 线程更新视图状态。

use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use uuid::Uuid;

use trade_core::models::user::{CreateUserRequest, UpdateUserRequest, UserResponse};

use crate::gateway::Gateway;
use crate::ui::PanelStatus;

/// 单页请求的用户数量。
const PAGE_SIZE: u32 = 10;

/// 用户表格的数据源与行渲染。
struct UserRows {
    rows: Vec<UserResponse>,
    owner: WeakEntity<UserPanel>,
}

impl TableDelegate for UserRows {
    fn columns_count(&self, _: &App) -> usize {
        5
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        match col {
            0 => Column::new("id", "ID").width(px(210.)),
            1 => Column::new("name", "名称").width(px(140.)),
            2 => Column::new("email", "邮箱").width(px(220.)),
            3 => Column::new("created_at", "创建时间").width(px(190.)),
            _ => Column::new("actions", "操作").width(px(150.)),
        }
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        match col {
            0 => Some(self.rows[row].id.to_string().into()),
            1 => Some(self.rows[row].name.clone().into()),
            2 => Some(self.rows[row].email.clone().into()),
            3 => Some(self.rows[row].created_at.to_rfc3339().into()),
            4 => Some("编辑 / 删除".into()),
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
        if col == 4 {
            let id = self.rows[row].id;
            let edit_owner = self.owner.clone();
            let delete_owner = self.owner.clone();
            return h_flex()
                .gap_1()
                .child(
                    Button::new(("edit-user", row))
                        .xsmall()
                        .label("编辑")
                        .on_click(cx.listener(
                            move |_, _: &ClickEvent, window: &mut Window, cx| {
                                if let Some(owner) = edit_owner.upgrade() {
                                    owner.update(cx, |panel, cx| {
                                        panel.start_edit(id, window, cx);
                                    });
                                }
                            },
                        )),
                )
                .child(
                    Button::new(("delete", row))
                        .danger()
                        .xsmall()
                        .label("删除")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _: &mut Window, cx| {
                            if let Some(owner) = delete_owner.upgrade() {
                                owner.update(cx, |panel, cx| panel.delete_user(id, cx));
                            }
                        })),
                )
                .into_any_element();
        }
        div().into_any_element()
    }
}

/// 用户信息管理视图。
pub struct UserPanel {
    name: Entity<InputState>,
    email: Entity<InputState>,
    gateway: Option<Arc<dyn Gateway>>,
    table: Entity<TableState<UserRows>>,
    page: u32,
    total: i64,
    editing: Option<Uuid>,
    status: PanelStatus,
}

impl UserPanel {
    /// 创建用户面板及其输入框、表格实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("名称"));
        let email = cx.new(|cx| InputState::new(window, cx).placeholder("邮箱"));
        let owner = cx.weak_entity();
        let table = cx.new(|cx| {
            let delegate = UserRows {
                rows: Vec::new(),
                owner,
            };
            TableState::new(delegate, window, cx)
        });

        Self {
            name,
            email,
            gateway: None,
            table,
            page: 1,
            total: 0,
            editing: None,
            status: PanelStatus::Disconnected,
        }
    }

    /// 接收根视图建立或清除的网关连接。
    pub fn set_gateway(&mut self, gateway: Option<Arc<dyn Gateway>>, cx: &mut Context<Self>) {
        self.gateway = gateway;
        self.page = 1;
        self.total = 0;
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

    /// 后台加载指定页用户列表。
    fn load_page(&mut self, page: u32, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        self.status = PanelStatus::Loading;
        self.page = page;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.list_users(page, PAGE_SIZE) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(user_page) => {
                            panel.total = user_page.total;
                            panel.table.update(cx, |table, cx| {
                                table.delegate_mut().rows = user_page.items;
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

    fn start_edit(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(user) = self
            .table
            .read(cx)
            .delegate()
            .rows
            .iter()
            .find(|user| user.id == id)
            .cloned()
        else {
            return;
        };

        self.editing = Some(id);
        self.name
            .update(cx, |state, cx| state.set_value(user.name, window, cx));
        self.email
            .update(cx, |state, cx| state.set_value(user.email, window, cx));
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        for input in [&self.name, &self.email] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        cx.notify();
    }

    /// 后台创建或更新用户，并在成功后刷新列表。
    fn submit_user(&mut self, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        let name = self.name.read(cx).value().trim().to_owned();
        let email = self.email.read(cx).value().trim().to_owned();
        if name.is_empty() || email.is_empty() {
            self.status = PanelStatus::Error("名称和邮箱不能为空".to_owned());
            cx.notify();
            return;
        }

        if let Some(id) = self.editing {
            let request = UpdateUserRequest {
                name: Some(name),
                email: Some(email),
            };
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { gateway.update_user(id, request) })
                    .await;
                if let Some(this) = this.upgrade() {
                    this.update(cx, |panel, cx| match result {
                        Ok(_) => {
                            panel.editing = None;
                            panel.load_page(panel.page, cx);
                        }
                        Err(error) => {
                            panel.status = PanelStatus::Error(error.to_string());
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
            return;
        }

        let request = CreateUserRequest { name, email };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.create_user(request) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(_) => panel.load_page(panel.page, cx),
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 后台软删除用户并在成功后刷新当前页。
    fn delete_user(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(gateway) = self.gateway.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { gateway.delete_user(id) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| match result {
                    Ok(()) => panel.load_page(panel.page, cx),
                    Err(error) => {
                        panel.status = PanelStatus::Error(error.to_string());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 新建或编辑用户输入行。
    fn form_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.editing.is_some();
        let mut bar = h_flex()
            .gap_2()
            .child(
                div()
                    .w(px(180.))
                    .child(Input::new(&self.name).small().aria_label("用户名")),
            )
            .child(
                div()
                    .w(px(220.))
                    .child(Input::new(&self.email).small().aria_label("邮箱")),
            )
            .child(
                Button::new("submit-user")
                    .primary()
                    .small()
                    .label(if editing {
                        "保存修改"
                    } else {
                        "新建用户"
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        this.submit_user(cx);
                    })),
            );
        if editing {
            bar = bar.child(Button::new("cancel-user").small().label("取消").on_click(
                cx.listener(|this, _: &ClickEvent, window: &mut Window, cx| {
                    this.cancel_edit(window, cx);
                }),
            ));
        }
        bar
    }

    /// 分页控制行。
    fn pagination_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_prev = self.page > 1;
        let has_next = i64::from(self.page) * i64::from(PAGE_SIZE) < self.total;

        h_flex()
            .gap_2()
            .child(
                Button::new("prev")
                    .small()
                    .label("上一页")
                    .disabled(!has_prev)
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        if this.page > 1 {
                            let page = this.page - 1;
                            this.load_page(page, cx);
                        }
                    })),
            )
            .child(
                div()
                    .text_sm()
                    .child(format!("第 {} 页 · 共 {} 条", self.page, self.total)),
            )
            .child(
                Button::new("next")
                    .small()
                    .label("下一页")
                    .disabled(!has_next)
                    .on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                        let page = this.page + 1;
                        this.load_page(page, cx);
                    })),
            )
    }
}

impl Render for UserPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.gateway.is_some();
        let status = self.status.text();
        let is_error = self.status.is_error();

        let mut root = v_flex().size_full().p_4().gap_3();

        if connected {
            root = root
                .child(self.form_bar(cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(DataTable::new(&self.table).stripe(true)),
                )
                .child(self.pagination_bar(cx));
        } else {
            root = root.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(cx.theme().muted_foreground)
                    .child("请先连接服务"),
            );
        }

        root.child(
            div()
                .text_sm()
                .text_color(if is_error {
                    cx.theme().danger
                } else {
                    cx.theme().muted_foreground
                })
                .child(status),
        )
    }
}
