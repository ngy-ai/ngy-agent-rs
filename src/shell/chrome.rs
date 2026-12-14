//! The frame around the page: the sidebar, the title line, and the body that
//! picks which page to draw.
//!
//! The sidebar is the source's `navigation.js` copied literally — four groups,
//! fourteen items (ADR-017) — and it owns the only place a page is chosen.

use crate::*;

impl Shell {
    pub(crate) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let current = self.page;
        // Four groups, as in the source app. `SidebarGroup` draws the heading and
        // owns the items, which is why the groups are the sidebar's children
        // rather than a flat menu with heading rows wedged in.
        let mut groups = Vec::new();
        let lang = self.lang;
        for (group, pages) in NAV_GROUPS {
            let mut items = SidebarGroup::new(tr(lang, group));
            for &page in pages {
                let target = weak.clone();
                items = items.child(
                    SidebarMenuItem::new(page.label(lang))
                        .id(page.id())
                        .active(page == current)
                        // 侧栏菜单项自带悬停态（`sidebar/menu.rs` 用
                        // `sidebar_accent.opacity(0.8)`），所以这里直接用 `on_click`，
                        // 不经过 `Clickable`——再过一遍会把组件的选中态底色盖掉。
                        .on_click(move |_, _, app| {
                            let _ = target.update(app, |this, cx| {
                                this.page = page;
                                // Entering the console from the sidebar means "all
                                // conversations"; a workspace scope is set only by
                                // opening a workspace.
                                if page == Page::Tasks {
                                    this.workspace_scope = None;
                                }
                                // 窄窗里侧栏是临时拉开的：选完一页就该收回去，
                                // 否则页面还没看，先被它占了 255（ADR-055）。
                                this.sidebar_open = false;
                                cx.notify();
                            });
                        }),
                );
            }
            groups.push(items);
        }

        let theme = cx.theme();
        let header = v_flex()
            .px_3()
            .py_2()
            .gap_1()
            .child(div().text_base().child("ngy agent"))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "guiLocalRun")),
            );

        // 外观是这扇窗里唯一一个「设置」级的选择，所以放在导航脚下，而不是另开一页：
        // 它得在任何页面都点得到，而它改的正是整扇窗的底（ADR-051）。点一下走一档
        // （跟随系统 → 浅色 → 深色），标签写**当前值**——「跟随系统」不是藏起来的
        // 默认，是循环里的一档，所以不用再解释「怎么回到自动」。
        let choice = self.theme_choice;
        let theme_weak = weak.clone();
        let theme_toggle = div()
            .id("theme-toggle")
            .w_full()
            .px_2()
            .py_1()
            .rounded(theme.radius)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(format!(
                "{} · {}",
                tr(lang, "guiAppearance"),
                choice.label(lang)
            ))
            .click(theme, move |_, window, cx| {
                let target = theme_weak.clone();
                let _ = target.update(cx, |this, cx| {
                    this.theme_choice = this.theme_choice.next();
                    apply_appearance(this.theme_choice, window, cx);
                    save_ui_prefs(UiPrefs {
                        theme: this.theme_choice,
                        lang: this.lang,
                    });
                    cx.notify();
                });
            });

        // 语言：六档摊成两行 chip，不做下拉。这扇窗里已经有一个同样的先例（工具页的
        // 「描述：中文 / English」），而下拉要弹出层、要焦点、要「点外面关掉」——为一个
        // 六选一的东西把这些引进来不值。每枚写的是**那门语言自己的名字**，一个只读得懂
        // 俄语的人不用先认得「Russian」才知道点哪个（ADR-061）。
        let mut languages = h_flex().flex_wrap().gap_1().px_2().child(
            div()
                .w_full()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "languageLabel")),
        );
        for option in i18n::LOCALES {
            let active = option == lang;
            let target = weak.clone();
            languages = languages.child(
                div()
                    .id(SharedString::from(format!("lang-chip-{}", option.code())))
                    .px_2()
                    .py(px(2.))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .text_xs()
                    .text_color(if active {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .cursor_pointer()
                    .child(option.native())
                    .click(theme, move |_, _, cx| {
                        let _ = target.update(cx, |this, cx| {
                            if this.lang == option {
                                return;
                            }
                            this.lang = option;
                            save_ui_prefs(UiPrefs {
                                theme: this.theme_choice,
                                lang: this.lang,
                            });
                            cx.notify();
                        });
                    }),
            );
        }

        let footer = v_flex()
            .w_full()
            .gap_1()
            .pb_2()
            .child(theme_toggle)
            .child(languages);

        let mut sidebar = Sidebar::new("shell-nav")
            .collapsible(if self.narrow {
                SidebarCollapsible::Offcanvas
            } else {
                SidebarCollapsible::None
            })
            .collapsed(self.narrow && !self.sidebar_open)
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
        let mut row = h_flex().items_center().gap_3();
        if self.narrow {
            let weak: WeakEntity<Self> = cx.weak_entity();
            row = row.child(
                SidebarToggleButton::new()
                    .collapsed(!self.sidebar_open)
                    .accessibility_label(tr(self.lang, "guiSidebar"))
                    .on_click(move |_, _, app| {
                        let _ = weak.update(app, |this, cx| {
                            this.sidebar_open = !this.sidebar_open;
                            cx.notify();
                        });
                    }),
            );
        }
        row.child(div().text_2xl().child(self.page.label(self.lang)))
            .into_any_element()
    }

    pub(crate) fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        // 标题行先建：它要 `cx` 的可变借用（按钮的回调），而 `theme` 拿的是不可变借用，
        // 两者不能同时活着。
        let title = self.page_title(cx);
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
        let padding = if self.narrow {
            NARROW_PAGE_PADDING
        } else {
            PAGE_PADDING
        };
        let mut page = v_flex()
            .flex_1()
            .h_full()
            .min_w(px(CONTENT_MIN_WIDTH))
            .p(px(padding))
            .gap_4()
            .child(title)
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(self.page.summary(self.lang)),
            );
        if let Some(error) = &self.error {
            page = page.child(
                div()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.danger)
                    .text_sm()
                    .child(error.clone()),
            );
        }

        let content = match self.page {
            Page::Overview => self.overview(cx),
            Page::Tasks => self.tasks_page(cx),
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
            Page::Workspaces => self.settings_table(cx),
        };
        // 横向滚动在这里没有可见的滚动条：gpui 只为它预留布局宽度，不画它；会画的是
        // gpui-component 的 `overflow_x_scrollbar`，但它把内容改成 `w_auto`，1280 下
        // 卡片就拉成一排不再换行（ADR-059 有实拍）。所以下限仍钉在 1009。
        //
        // 纵向同理：`overflow_y_scroll` 只裁不画，内容比窗口高时界面上没有「下面还有」
        // 的线索。
        v_flex()
            .id("page-scroll")
            .flex_1()
            .h_full()
            .overflow_x_scroll()
            .child(page.child(content))
            .into_any_element()
    }
}
