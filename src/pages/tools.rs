//! The tools page: the two backend panels and the searchable catalog.
//!
//! The catalog is code, not rows — `dao-rs`'s generated `catalog.rs` — so the
//! page's filtering is the only query here. Keys are described, never printed:
//! a screenshot would otherwise capture them (ADR-025).

use gpui_kit::assets::IconName;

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
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            // A tab switch starts at the top: keeping the catalog's
                            // offset would drop the reader halfway into the list.
                            this.tools_tab = tab;
                            this.tools_scroll = ScrollHandle::default();
                            this.tools_write_error = None;
                            // The source remounts the manager on a tab switch, so the
                            // backend form re-seeds from the saved config (ADR-343).
                            this.sync_web_backend_form(tab, window, cx);
                            cx.notify();
                        });
                    }),
            );
        }

        // 标题栏右侧：源 `ToolsPage.jsx` 的刷新按钮（每档自己的提示语）在前，
        // 清单档的语言开关在后。
        let refresh_label = tr(
            self.lang,
            match self.tools_tab {
                ToolsTab::Catalog => "toolListRefresh",
                ToolsTab::WebSearch => "webSearchRefresh",
                ToolsTab::WebFetch => "webFetchRefresh",
            },
        );
        let refresh_tab = self.tools_tab;
        strip = strip.child(div().flex_1()).child(toolbar_icon_button(
            theme,
            SharedString::from("tools-refresh"),
            refresh_label,
            IconName::RefreshCw,
            weak.clone(),
            move |this, window, cx| this.refresh_tools_tab(refresh_tab, window, cx),
        ));

        // 语言开关照源放在标题栏，且只在清单这一档出现：网络两档没有描述可切
        // （`canToggleLanguage = tab.key === "tools" && locale !== "en"`）。它只
        // 改**显示**哪种语言，不改搜索——行下方的注释与 ADR-046 说的是同一件事。
        if self.tools_tab == ToolsTab::Catalog {
            strip = strip.children(description_toggle(
                theme,
                self.lang,
                self.show_english,
                SharedString::from("tools-language-toggle"),
                weak.clone(),
            ));
        }

        let body = match self.tools_tab {
            ToolsTab::Catalog => self.tool_catalog(theme, &keyword, weak.clone()),
            ToolsTab::WebSearch | ToolsTab::WebFetch => {
                self.web_backend_form(self.tools_tab, theme, weak.clone(), cx)
            }
        };

        let mut page = v_flex().flex_1().min_h(px(0.)).gap_4().child(strip);
        if let Some(error) = &self.tools_write_error {
            page = page.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        page.child(body).into_any_element()
    }

    /// The inventory tab. It is code, not rows (`dao_rs::TOOLS`), and the admin
    /// groups it by category instead of listing 32 names flat — a reader looking
    /// for "what can touch the network" should not have to scan file tools first.
    ///
    /// 与源页面同形：一句提示、一条搜索栏，然后按类别分组。筛掉的组整组不画，
    /// 组头数字是该组**命中**的行数——`groupTools` 只把有行的类别放进桶里，所以
    /// 源也不会留下空组标题。
    ///
    /// Descriptions are cut at 140 characters, like the source row; the full text,
    /// the parameter schema and the test form open in the modal layer from the
    /// row's「查看」button (ADR-110 / ADR-337).
    /// 行内只画摘要；点击行末「查看」打开带遮罩的模态层，遮罩或关闭按钮收起。
    pub(crate) fn tool_catalog(
        &self,
        theme: &Theme,
        keyword: &str,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        // 描述实际显示哪一套：开关只在简繁里有效，其余三档恒为英文（注册表只有
        // 中文与英文两套描述）。这一页每一处用到描述的地方都问同一个答案。
        let english = description_in_english(self.lang, self.show_english);
        let matched = dao_rs::TOOLS
            .iter()
            .filter(|tool| tool_matches(keyword, tool))
            .count();
        let total = dao_rs::TOOLS.len();

        let mut content = v_flex().gap_4();

        for (category, label) in tool_categories() {
            let tools: Vec<&dao_rs::ToolSpec> = dao_rs::TOOLS
                .iter()
                .filter(|tool| tool.category == category && tool_matches(keyword, tool))
                .collect();
            if tools.is_empty() {
                continue;
            }
            let mut rows = v_flex();
            for tool in &tools {
                let agents = agent_names(tool, &self.data.agents, self.lang);
                rows = rows.child(tool_row(
                    theme,
                    tool,
                    &agents,
                    english,
                    weak.clone(),
                    self.lang,
                ));
            }
            content = content.child(
                v_flex()
                    .gap_2()
                    .child(
                        // 数量跟着标题，不占右端一列（ADR-070）。
                        div()
                            .text_sm()
                            .child(category_title(label, self.lang, tools.len())),
                    )
                    .child(
                        table_frame(theme)
                            .child(tool_header(theme, self.lang))
                            .child(rows),
                    ),
            );
        }

        // `toolListEmpty` 与 `managerSearchNoMatch` 是两句不同的话：前者说清单本身
        // 是空的，后者说筛选把行都筛掉了——把后者说成「暂无」，会让人去查注册表，
        // 而问题在搜索框里。
        let list: AnyElement = if matched == 0 {
            empty_note(
                theme,
                if total == 0 {
                    tr(self.lang, "toolListEmpty")
                } else {
                    tr(self.lang, "managerSearchNoMatch")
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
                            .child(tr(self.lang, "toolManagerHint")),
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
