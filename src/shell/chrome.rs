//! The frame around the page: the sidebar, the title line, and the body that
//! picks which page to draw.
//!
//! The sidebar is the source's `navigation.js` copied literally — four groups
//! (ADR-017), plus the window's own 外观与语言 tab under 系统 (ADR-127/128) — and
//! it owns the only place a page is chosen.

use std::time::Duration;

use gpui_kit::assets::IconName;

use crate::*;

/// 侧栏脚部的系统时间，格式与 `toLocaleString()` 的 zh-CN 输出一致
/// （`2026/12/15 14:35:11`）。
pub(crate) fn system_time_text() -> String {
    use chrono::Local;
    Local::now().format("%Y/%m/%d %H:%M:%S").to_string()
}

impl Shell {
    pub(crate) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let current = self.page;
        let lang = self.lang;
        let icon_collapsed = !self.narrow && self.nav_collapsed;
        // Four groups, as in the source app. `SidebarGroup` draws the heading and
        // owns the items; a closed group keeps its heading and simply drops the
        // children, with the chevron in the group's suffix flipping back open.
        let mut groups = Vec::new();
        for (index, (group, pages)) in NAV_GROUPS.iter().enumerate() {
            let is_closed = self.closed_nav_groups.contains(&index);
            let mut items = Vec::new();
            if !is_closed {
                for &page in *pages {
                    let target = weak.clone();
                    items.push(
                        SidebarMenuItem::new(page.label(lang))
                            .id(page.id())
                            .active(page == current)
                            // 侧栏菜单项自带悬停态（`sidebar/menu.rs` 用
                            // `sidebar_accent.opacity(0.8)`），所以这里直接用 `on_click`，
                            // 不经过 `Clickable`——再过一遍会把组件的选中态底色盖掉。
                            .on_click(move |_, _, app| {
                                let _ = target.update(app, |this, cx| {
                                    this.page = page;
                                    // `handleNavigate` resets the console to 任务详情 on
                                    // every sidebar click; the log tab stays one click away.
                                    this.task_pane.tab = TaskTab::Detail;
                                    this.events_scroll = ScrollHandle::default();
                                    // Entering the console from the sidebar means "all
                                    // conversations"; a workspace scope is set only by
                                    // opening a workspace. 任务台是工作台首页，从导航点它时
                                    // 回到无侧栏的工作台视图。
                                    if page == Page::Tasks {
                                        this.workspace_scope = None;
                                        this.workbench.management_view = false;
                                    }
                                    // 窄窗里侧栏是临时拉开的：选完一页就该收回去，
                                    // 否则页面还没看，先被它占了 255（ADR-055）。
                                    this.sidebar_open = false;
                                    cx.notify();
                                });
                            }),
                    );
                }
            }
            let toggle_target = weak.clone();
            let toggle = move |_: &mut Window, _: &mut App| {
                let target = toggle_target.clone();
                Button::new(format!("nav-group-{index}"))
                    .ghost()
                    .compact()
                    .icon(Icon::new(if is_closed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    }))
                    .on_click(move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            if let Some(position) = this
                                .closed_nav_groups
                                .iter()
                                .position(|&item| item == index)
                            {
                                this.closed_nav_groups.remove(position);
                            } else {
                                this.closed_nav_groups.push(index);
                            }
                            cx.notify();
                        });
                    })
            };
            groups.push(
                SidebarGroup::new(tr(lang, group))
                    .suffix(toggle)
                    .children(items),
            );
        }

        let theme = cx.theme();
        let brand = div()
            .size(px(28.))
            .flex_shrink_0()
            .rounded_lg()
            .bg(theme.primary)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.primary_foreground)
                    .child("N"),
            );
        let mut header = h_flex().w_full().items_center().gap_2().px_3().py_2();
        if icon_collapsed {
            header = header.justify_center().child(brand);
        } else {
            let toggle_weak = weak.clone();
            header = header.child(brand).child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr(lang, "appTitle")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "appSubtitle")),
                    ),
            );
            if !self.narrow {
                header = header.child(
                    SidebarToggleButton::new()
                        .collapsed(self.nav_collapsed)
                        .accessibility_label(tr(
                            lang,
                            if self.nav_collapsed {
                                "navExpand"
                            } else {
                                "navCollapse"
                            },
                        ))
                        .on_click(move |_, _, app| {
                            let _ = toggle_weak.update(app, |this, cx| {
                                this.nav_collapsed = !this.nav_collapsed;
                                cx.notify();
                            });
                        }),
                );
            }
        }

        let health = self.data.health;
        let dot = div().size(px(7.)).rounded_full().bg(match health {
            Health::Ok => theme.success,
            Health::Unavailable => theme.danger,
        });
        // 自动更新（ADR-299）：版本号常驻脚部，「检查更新」是手动入口；结果在
        // 正文顶部的更新条里说，脚部不再复制一份状态。
        let check_update_target: WeakEntity<Self> = cx.weak_entity();
        let footer = if icon_collapsed {
            h_flex()
                .w_full()
                .justify_center()
                .pb_3()
                .child(dot)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_1()
                .px_3()
                .pb_3()
                .child(
                    h_flex().items_center().gap_2().child(dot).child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} · {}",
                                tr(lang, "healthLabel"),
                                match health {
                                    Health::Ok => tr(lang, "healthOk"),
                                    Health::Unavailable => tr(lang, "healthUnavailable"),
                                }
                            )),
                    ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{} · {}",
                            tr(lang, "sidebarSystemTime"),
                            self.now_text
                        )),
                )
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                        )
                        .child(
                            action_button(theme, tr(lang, "guiCheckUpdate"), false)
                                .id("sidebar-check-update")
                                .click(theme, move |_, _, app| {
                                    let target = check_update_target.clone();
                                    let _ = target.update(app, |this, cx| {
                                        this.start_update_check(true, cx);
                                    });
                                }),
                        ),
                )
                .into_any_element()
        };

        let mut sidebar = Sidebar::new("shell-nav")
            .h_full()
            .collapsible(if self.narrow {
                SidebarCollapsible::Offcanvas
            } else {
                SidebarCollapsible::Icon
            })
            .collapsed(if self.narrow {
                !self.sidebar_open
            } else {
                self.nav_collapsed
            })
            .header(header);
        for group in groups {
            sidebar = sidebar.child(group);
        }
        sidebar.footer(footer)
    }

    /// 页面标题那一行。窄窗里侧栏是收起的，必须留一个看得见的入口把它拉回来，
    /// 否则导航就只剩启动时那一页——收起来省下的宽度会把「怎么回去」一起收走
    /// （ADR-055）。宽窗没有这个按钮：侧栏一直在，按钮只会是个多余的方块。
    pub(crate) fn page_title(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let mut row = h_flex().items_center().gap_3();
        if self.narrow && self.workbench.management_view {
            let weak: WeakEntity<Self> = cx.weak_entity();
            row = row.child(
                SidebarToggleButton::new()
                    .collapsed(!self.sidebar_open)
                    .accessibility_label(tr(lang, "guiSidebar"))
                    .on_click(move |_, _, app| {
                        let _ = weak.update(app, |this, cx| {
                            this.sidebar_open = !this.sidebar_open;
                            cx.notify();
                        });
                    }),
            );
        }
        let agent_workbench = self.page == Page::Tasks && !self.workbench.management_view;
        if agent_workbench {
            // 页头仍是产品名「智能体」一行大字，下面补一行当前工作区（ADR-172）：
            // 左侧会话列会被状态栏按钮收起，收起后这里是唯一还标着工作区的地方。
            // 名字与右侧资源管理面板共用同一优先级，不会出现两处指不同目录。
            let mut header = v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_2xl().child(tr(lang, "guiAgentWorkbenchTitle")));
            if let Some(name) = self.current_workspace_name() {
                header = header.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(format!("{} · {}", tr(lang, "workspaceScopeLabel"), name)),
                );
            }
            row = row.child(header);
        } else {
            // 源 `AppTopbar`：上面一行小组名（工作台 / 构建 / 模型服务 / 系统），
            // 下面一行页面标题。`min_w_0` 是为长语言留的——标题再长也不该把右侧
            // 按钮挤出窗口（ADR-064 的教训）。
            let group = NAV_GROUPS
                .iter()
                .find(|(_, pages)| pages.contains(&self.page))
                .map(|(group, _)| *group)
                .unwrap_or("navGroupWorkspace");
            row = row.child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, group)),
                    )
                    .child(div().text_2xl().child(self.page.label(lang))),
            );
        }
        if let Some(actions) = self.header_actions(cx) {
            row = row.child(div().flex_shrink_0().child(actions));
        }
        row.into_any_element()
    }

    /// 每秒刷新一次侧栏脚部的系统时间（源 `setInterval(..., 1000)`）。
    /// 窗口销毁后 `upgrade` 落空，循环自己退出。
    pub(crate) fn start_clock(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Some(shell) = this.upgrade() else {
                    break;
                };
                shell.update(cx, |this, cx| {
                    let next = system_time_text();
                    if this.now_text != next {
                        this.now_text = next;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 标题行右端的动作位。
    ///
    /// 源 web 端每个管理面板都是同一个 `panel-titlebar`：左边「标题 + 说明」，
    /// 右边「刷新 / 新建」（`ProviderManager.jsx` 的 `.manager-toolbar-actions`）。
    /// 桌面窗口的标题与说明由这里画，所以按钮也得挂在这一行——挂在页面内容里
    /// 会掉到标题下面、跑到左边去（ADR-066）。
    fn header_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.page {
            Page::Providers => Some(self.providers_header_actions(cx)),
            Page::Models => Some(self.models_header_actions(cx)),
            Page::Mcp => Some(self.mcp_header_actions(cx)),
            Page::Permissions => Some(self.permissions_header_actions(cx)),
            Page::Denylist => Some(self.denylist_header_actions(cx)),
            Page::Memories => Some(self.memories_header_actions(cx)),
            Page::Agents => Some(self.agents_header_actions(cx)),
            Page::Workspaces => Some(self.workspaces_header_actions(cx)),
            Page::Skills => Some(self.skills_header_actions(cx)),
            Page::Schedules => self.schedules_header_actions(cx),
            Page::FileEditors => Some(self.file_editors_header_actions(cx)),
            _ => None,
        }
    }

    pub(crate) fn body(&self, cx: &mut Context<Self>, available_width: f32) -> AnyElement {
        // 标题行先建：它要 `cx` 的可变借用（按钮的回调），而 `theme` 拿的是不可变借用，
        // 两者不能同时活着。
        let title = self.page_title(cx);
        let update_banner = self.update_banner(cx);
        let theme = cx.theme();
        // A failed load is a banner over an otherwise empty page, not a different
        // page: the web admin keeps rendering the overview with zeroed counters
        // and an "unavailable" health, and that is the state an operator can act
        // on (it still says where the data should have come from).
        // 表格按 977 设计（`CONTENT`）。窗口窄于它时，整页横向滚动，而不是把右边
        // 一列裁掉：裁掉的那一列用户既看不见也点不到，滚一下至少还在（ADR-049）。
        //
        // 窄窗（< 1280）先把侧栏让出去，页面拿回那 255（ADR-055）：从 1280 掉到 1024
        // 时，少的是侧栏而不是表格的右列。留白同时收到 16，多留一点给内容。
        let management = self.workbench.management_view;
        let padding = if management {
            if self.narrow {
                NARROW_PAGE_PADDING
            } else {
                PAGE_PADDING
            }
        } else if self.narrow || self.workbench.right_panel.is_some() {
            NARROW_PAGE_PADDING
        } else {
            PAGE_PADDING
        };
        // 管理页仍按 977 的表格宽度保底；工作台（默认无侧栏、可能带右侧停靠面板）由
        // 合并后的任务面板自己分宽度，不设 977 下限，否则停靠 320 的面板时会把任务面板挤出窗。
        let min_width = if management { CONTENT_MIN_WIDTH } else { 0. };
        // 工作台任务台页的页头只有一行产品名，不再挂页面副标题（用户指定）。
        let agent_workbench = self.page == Page::Tasks && !management;
        let mut heading = v_flex().gap_4().child(title);
        if !agent_workbench {
            heading = heading.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(self.page.summary(self.lang)),
            );
        }
        // 状态栏智能体按钮收起任务面板时，页头「智能体」也一起收起（ADR-161）：
        // 否则整列空了却还留一个标题，看着像没关掉。其它页面不受这个开关影响。
        let heading_visible = workbench_task_heading_visible(
            management,
            self.page,
            self.workbench.console_pane_visible,
        );
        // 任务台正文（任务列表 + 任务窗口）不套页面 padding：任务窗口贴内容区
        // 左右与底边，红框里的左右下白边消失（用户要求 2026-12-16）；页头自己留白。
        let tasks = self.page == Page::Tasks;
        let mut page = v_flex()
            .flex_grow(1.)
            .flex_basis(px(0.))
            .h_full()
            .min_w(px(min_width))
            .gap_4();
        if heading_visible {
            if tasks {
                page = page.child(div().px(px(padding)).pt(px(padding)).child(heading));
            } else {
                page = page.p(px(padding)).child(heading);
            }
        }
        if let Some(error) = &self.error {
            let banner = div()
                .p_4()
                .rounded_lg()
                .border_1()
                .border_color(theme.danger)
                .text_sm()
                .child(error.clone());
            if tasks {
                page = page.child(div().px(px(padding)).child(banner));
            } else {
                page = page.child(banner);
            }
        }
        if let Some(banner) = update_banner {
            if tasks {
                page = page.child(div().px(px(padding)).child(banner));
            } else {
                page = page.child(banner);
            }
        }

        let content = match self.page {
            Page::Overview => self.overview(cx),
            Page::Tasks => self.tasks_page(cx, padding, available_width),
            Page::Schedules => self.schedules_page(cx),
            Page::Tools => self.tools_page(cx),
            Page::Config => self.config_page(cx),
            Page::Skills => self.skills_page(cx),
            Page::Permissions => self.permissions_page(cx),
            Page::Denylist => self.denylist_page(cx),
            Page::Memories => self.memories_page(cx),
            Page::Agents => self.agents_page(cx),
            Page::Models => self.models_page(cx),
            Page::Providers => self.providers_page(cx),
            Page::Mcp => self.mcp_page(cx),
            Page::Workspaces => self.workspaces_page(cx),
            Page::Appearance => self.appearance_page(cx),
            Page::FileEditors => self.file_editors_page(cx),
        };
        // 横向滚动在这里没有可见的滚动条：gpui 只为它预留布局宽度，不画它；会画的是
        // gpui-component 的 `overflow_x_scrollbar`，但它把内容改成 `w_auto`，1280 下
        // 卡片就拉成一排不再换行（ADR-059 有实拍）。所以下限仍钉在 1009。
        //
        // 纵向同理：`overflow_y_scroll` 只裁不画，内容比窗口高时界面上没有「下面还有」
        // 的线索。
        v_flex()
            .id("page-scroll")
            .flex_grow(1.)
            .flex_basis(px(0.))
            .h_full()
            .overflow_x_scroll()
            .child(page.child(content))
            .into_any_element()
    }
}
