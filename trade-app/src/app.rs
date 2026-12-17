//! 应用根视图：侧边导航与内容区装配。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::ui::user::UserPanel;

/// 应用内可切换的功能页面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// 用户信息管理。
    Users,
    /// 行情展示（后续阶段接入）。
    Market,
    /// 仓位管理（后续阶段接入）。
    Position,
}

impl Page {
    const ALL: [Page; 3] = [Page::Users, Page::Market, Page::Position];

    fn index(self) -> usize {
        match self {
            Self::Users => 0,
            Self::Market => 1,
            Self::Position => 2,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Users => "用户管理",
            Self::Market => "行情展示",
            Self::Position => "仓位管理",
        }
    }
}

/// 应用根视图，持有当前页面与各页面子视图。
pub struct TradeApp {
    page: Page,
    users: Entity<UserPanel>,
}

impl TradeApp {
    /// 创建根视图与用户面板子视图。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let users = cx.new(|cx| UserPanel::new(window, cx));
        Self {
            page: Page::Users,
            users,
        }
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
}

impl Render for TradeApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.page;
        let users = self.users.clone();

        let content: AnyElement = match current {
            Page::Users => users.clone().into_any_element(),
            Page::Market => placeholder("行情模块将在后续阶段接入"),
            Page::Position => placeholder("仓位模块将在后续阶段接入"),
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
            .child(div().flex_1().min_w_0().h_full().child(content))
    }
}

/// 尚未实现的页面的占位内容。
fn placeholder(text: &'static str) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(text)
        .into_any_element()
}
