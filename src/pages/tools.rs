//! The tools page: the two backend panels and the searchable catalog.
//!
//! The catalog is code, not rows — `dao-rs`'s generated `catalog.rs` — so the
//! page's filtering is the only query here. Keys are described, never printed:
//! a screenshot would otherwise capture them (ADR-025).

use crate::*;

impl Shell {
    /// The tools page: three tabs over one panel, as the source has it.
    ///
    /// The inventory is code, not rows (`dao_rs::TOOLS`); the two backend tabs are one
    /// `settings` row each. They share a page because the sidebar advertises one
    /// "tools" entry (`ToolsPage.jsx`), and because the two forms only make sense
    /// beside the tools they configure.
    pub(crate) fn tools_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        // 只读一次：列表与计数必须问同一个问题（`InputState::value` 不能在渲染中
        // 来回读两次而期望它不变）。
        let keyword = self.tool_search.read(cx).value().to_string();

        let mut strip = h_flex().gap_2();
        for tab in ToolsTab::ALL {
            let target = weak.clone();
            let active = self.tools_tab == tab;
            strip = strip.child(
                div()
                    .id(tab.id())
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .text_color(if active {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_sm()
                    .cursor_pointer()
                    .child(tab.label(self.lang))
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            // A tab switch starts at the top: keeping the catalog's
                            // offset would drop the reader halfway into the list.
                            this.tools_tab = tab;
                            this.tools_scroll = ScrollHandle::default();
                            cx.notify();
                        });
                    }),
            );
        }

        // 语言开关照源放在标题栏，且只在清单这一档出现：网络两档没有描述可切
        // （`canToggleLanguage = tab.key === "tools" && locale !== "en"`）。它只
        // 改**显示**哪种语言，不改搜索——行下方的注释与 ADR-046 说的是同一件事。
        if self.tools_tab == ToolsTab::Catalog {
            let target = weak.clone();
            let english = self.show_english;
            strip = strip.child(div().flex_1()).child(
                div()
                    .id("tools-language-toggle")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if english { theme.primary } else { theme.border })
                    .text_color(if english {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_sm()
                    .cursor_pointer()
                    .child(if english {
                        "描述：English"
                    } else {
                        "描述：中文"
                    })
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.show_english = !this.show_english;
                            cx.notify();
                        });
                    }),
            );
        }

        let body = match self.tools_tab {
            ToolsTab::Catalog => self.tool_catalog(theme, &keyword, weak.clone()),
            ToolsTab::WebSearch => web_backend_panel(
                theme,
                "tools-websearch-scroll",
                "联网搜索",
                &self.data.network.search,
                &dao_rs::SEARCH_PROVIDERS,
                "WEB_SEARCH_*",
                "页面上的设置优先于 .env 里的 WEB_SEARCH_*。只读视图：写入由 web 端的联网搜索面板完成。",
                self.lang,
            ),
            ToolsTab::WebFetch => web_backend_panel(
                theme,
                "tools-webfetch-scroll",
                "网页抓取",
                &self.data.network.fetch,
                &dao_rs::FETCH_PROVIDERS,
                "WEB_FETCH_*",
                "页面上的设置优先于 .env 里的 WEB_FETCH_*。只读视图：写入由 web 端的网页抓取面板完成。",
                self.lang,
            ),
        };

        v_flex()
            .flex_1()
            .min_h(px(0.))
            .gap_4()
            .child(strip)
            .child(body)
            .into_any_element()
    }

    /// The inventory tab. It is code, not rows (`dao_rs::TOOLS`), and the admin
    /// groups it by category instead of listing 32 names flat — a reader looking
    /// for "what can touch the network" should not have to scan file tools first.
    ///
    /// 与源页面同形：一句提示、一条搜索栏，然后按类别分组。筛掉的组整组不画，
    /// 组头数字是该组**命中**的行数——`groupTools` 只把有行的类别放进桶里，所以
    /// 源也不会留下空组标题。
    ///
    /// Descriptions are cut at 140 characters, like the source row; the full text and
    /// the parameter schema are a click away, in the row's detail block (ADR-048).
    /// 一行一画、展开的那一行带底色：桌面端的表格都点行，源每行末尾那颗「详情」
    /// 按钮在这里没有第二次必要。
    pub(crate) fn tool_catalog(
        &self,
        theme: &Theme,
        keyword: &str,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        let matched = dao_rs::TOOLS
            .iter()
            .filter(|tool| tool_matches(keyword, tool))
            .count();
        let total = dao_rs::TOOLS.len();

        let mut content = v_flex().gap_4();

        for (category, label) in tool_categories() {
            let tools: Vec<&dao_rs::ToolSpec> = dao_rs::TOOLS
                .iter()
                .filter(|tool| tool.category == category && tool_matches(&keyword, tool))
                .collect();
            if tools.is_empty() {
                continue;
            }
            let mut rows = v_flex();
            for tool in &tools {
                let agents = agent_names(tool, &self.data.agents);
                let open = self.tool_detail.as_deref() == Some(tool.name);
                rows = rows.child(tool_row(
                    theme,
                    tool,
                    &agents,
                    self.show_english,
                    open,
                    weak.clone(),
                ));
                if open {
                    rows = rows.child(tool_detail_block(
                        theme,
                        tool,
                        &self.data.agents,
                        self.show_english,
                        weak.clone(),
                    ));
                }
            }
            content = content.child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().child(label))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tools.len().to_string()),
                            ),
                    )
                    .child(table_frame(theme).child(tool_header(theme)).child(rows)),
            );
        }

        // `toolListEmpty` 与 `managerSearchNoMatch` 是两句不同的话：前者说清单本身
        // 是空的，后者说筛选把行都筛掉了——把后者说成「暂无」，会让人去查注册表，
        // 而问题在搜索框里。
        let list: AnyElement = if matched == 0 {
            empty_note(
                theme,
                if total == 0 {
                    "暂无工具"
                } else {
                    "没有匹配结果"
                },
            )
            .into_any_element()
        } else {
            content.into_any_element()
        };

        // 常显的竖直滚动条叠在列表自己的视口上（`Scrollbar` 读的是 handle 的
        // bounds，所以只要它是这个盒子的兄弟节点，位置就自动对）。gpui 的
        // `overflow_y_scroll` 只裁不画，没有这条，下面的分类看上去就是「没有了」。
        // 外面这层必须是 `v_flex`：`div()` 默认 `display: Block`，block 容器里
        // 的 `flex_1` 不起作用，列表又会按内容撑高、什么也滚不动。
        v_flex()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .child(
                v_flex()
                    .id("tools-catalog-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .gap_4()
                    .overflow_y_scroll()
                    .track_scroll(&self.tools_scroll)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("列出智能体可调用的全部工具，可查看权限门禁与参数结构。"),
                    )
                    .child(manager_search_bar(
                        theme,
                        &self.tool_search,
                        matched,
                        total,
                        self.lang,
                    ))
                    .child(list),
            )
            .child(Scrollbar::vertical(&self.tools_scroll).mode(ScrollbarMode::Always))
            .into_any_element()
    }
}
