//! The log column: one turn's events, each expandable to its detail.
//!
//! An expanded event shows the three views the source's `EventDetail.jsx`
//! offers — 深度思考 (only when the turn carries one), 友好展示, 原始文本 —
//! plus the two ways to open it bigger: 全屏查看 (a window-level overlay,
//! ADR-084's shape) and 在新窗口打开 (a second, chrome-less window rendering
//! the same detail). The friendly view itself is built in `crate::events`,
//! the port of `friendlyEvent.js`.

use crate::*;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::tab::{Tab, TabBar};

impl Shell {
    /// 展开在任务项下边的任务详情 / 任务日志面板（ADR-121）。原第三列合并进来，
    /// 所以这里没有自己的滚动体：外层任务列表列负责滚动，面板跟着行一起展开。
    /// 面板不再画边框（ADR-252），底色与 Accordion 项一起区分展开区，避免卡片套卡片。
    pub(crate) fn task_detail_panel(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        task: &Task,
    ) -> AnyElement {
        let mut panel = v_flex()
            .id(SharedString::from(format!(
                "task-detail-panel-{}",
                task.task_id
            )))
            .w_full()
            .min_w(px(0.))
            .gap_0()
            .p_3()
            .rounded_md()
            .bg(theme.muted.opacity(0.15))
            .child(self.task_panel_header(weak.clone(), "inline"));
        if let Some(alert) = self.reasoning_translation_alert("inline") {
            panel = panel.child(div().w_full().min_w(px(0.)).pt_2().pb_2().child(alert));
        }
        if !self.task_pane.todos.is_empty() {
            panel = panel.child(self.todo_panel(theme, weak.clone()));
        }
        if !self.task_pane.board.is_empty() {
            panel = panel.child(self.task_board_panel(theme));
        }
        panel
            .child(self.task_console_body(theme, weak, task, &self.tasks_scroll))
            .into_any_element()
    }

    /// 面板标题栏：页签在左，右侧是深度思考翻译、全屏与「在新窗口中打开」；
    /// 全屏层自己的标题栏把全屏按钮换成关闭按钮（ADR-121）。翻译按钮
    /// 放在页签行（ADR-250），点击后的状态提示改为内容区顶部 Alert（ADR-253）。
    fn task_panel_header(&self, weak: WeakEntity<Self>, scope: &'static str) -> AnyElement {
        let lang = self.lang;
        let mut right = h_flex().items_center().gap_1().flex_shrink_0();
        if !self.events.is_empty() {
            right = right.child(self.reasoning_translation_button(weak.clone(), scope));
        }
        if scope != "fullscreen" {
            let target = weak.clone();
            right = right.child(
                Button::new(SharedString::from(format!("{scope}-task-fullscreen")))
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::Maximize)
                    .tooltip(tr(lang, "eventFullscreen"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let target = target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.task_pane.panel_fullscreen = true;
                            cx.notify();
                        });
                    }),
            );
        }
        let window_target = weak.clone();
        right = right.child(
            Button::new(SharedString::from(format!("{scope}-task-open-window")))
                .ghost()
                .compact()
                .icon(gpui_kit::assets::IconName::ExternalLink)
                .tooltip(tr(lang, "eventOpenInNewTab"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let target = window_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.open_task_window(cx);
                        cx.notify();
                    });
                }),
        );
        if scope == "fullscreen" {
            let close_target = weak.clone();
            right = right.child(
                Button::new(SharedString::from(format!("{scope}-task-close")))
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::Close)
                    .tooltip(tr(lang, "eventFullscreenClose"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let target = close_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.close_task_panel_fullscreen();
                            cx.notify();
                        });
                    }),
            );
        }
        h_flex()
            .items_center()
            .gap_2()
            .w_full()
            .min_w(px(0.))
            .flex_wrap()
            .child(self.task_console_tabs(weak, scope))
            // 提示信息移到内容区后，这里仍需弹性占位把右侧按钮组推到行尾。
            .child(div().flex_1().min_w(px(0.)))
            .child(right)
            .into_any_element()
    }

    fn task_console_body(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        task: &Task,
        viewport: &ScrollHandle,
    ) -> AnyElement {
        match self.task_pane.tab {
            TaskTab::Detail => self.task_detail_body(theme, weak, task),
            TaskTab::Events => {
                let mut body = v_flex().w_full().min_w(px(0.)).gap_1().pt_2();
                if self.events.is_empty() {
                    body = body.child(empty_note(theme, tr(self.lang, "guiRoundNoEvents")));
                    return body.into_any_element();
                }
                body = body.child(self.event_log_toolbar(theme, weak.clone()));
                let visible = self.visible_events();
                if visible.is_empty() {
                    body = body.child(empty_note(theme, tr(self.lang, "eventFilterNoMatch")));
                }
                for event in visible {
                    body = body.child(self.event_card(theme, weak.clone(), event, viewport));
                }
                body = body.child(self.event_log_footer(theme, weak));
                body.into_any_element()
            }
        }
    }

    /// 任务日志工具栏（ADR-273）：类别多选下拉、内容搜索框、匹配计数与
    /// 展开 / 折叠全部（源 `EventFilterBar` + `EventTimeline` 的 bulk 按钮）。
    fn event_log_toolbar(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let categories = self.event_categories();
        let selected = &self.event_filter_categories;
        let category_label = if selected.is_empty() {
            tr(lang, "eventFilterAllCategories").to_string()
        } else if selected.len() == 1 {
            event_category_label(lang, &selected[0])
        } else {
            format!(
                "{} +{}",
                event_category_label(lang, &selected[0]),
                selected.len() - 1
            )
        };
        let toggle_target = weak.clone();
        let toggle = Button::new("event-filter-category")
            .outline()
            .compact()
            .text_xs()
            .label(category_label)
            .dropdown_caret(true)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let target = toggle_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.event_filter_menu_open = !this.event_filter_menu_open;
                    cx.notify();
                });
            });
        let mut bar = h_flex()
            .w_full()
            .min_w(px(0.))
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(toggle)
            .child(
                div()
                    .w(px(200.))
                    .child(Input::new(&self.event_filter_search).cleanable(true)),
            );
        let visible_count = self.visible_events().len();
        if visible_count != self.events.len() {
            bar = bar.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{visible_count} / {}", self.events.len())),
            );
        }
        bar = bar.child(div().flex_1().min_w(px(0.)));
        let collapse_target = weak.clone();
        let expand_target = weak.clone();
        bar = bar
            .child(
                Button::new("events-collapse-all")
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::ChevronsDownUp)
                    .tooltip(tr(lang, "eventsCollapseAll"))
                    .on_click(move |_, _, cx| {
                        let target = collapse_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.set_all_events_collapsed(true);
                            cx.notify();
                        });
                    }),
            )
            .child(
                Button::new("events-expand-all")
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::ChevronsUpDown)
                    .tooltip(tr(lang, "eventsExpandAll"))
                    .on_click(move |_, _, cx| {
                        let target = expand_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.set_all_events_collapsed(false);
                            cx.notify();
                        });
                    }),
            );
        let mut column = v_flex().w_full().min_w(px(0.)).gap_1().child(bar);
        if self.event_filter_menu_open {
            column = column.child(self.event_category_menu(theme, weak, &categories));
        }
        column.into_any_element()
    }

    /// 类别多选面板（源 `CategoryMenu` 的 checkbox 列表 + 全选 / 清空）。
    fn event_category_menu(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        categories: &[crate::events::EventCategoryCount],
    ) -> AnyElement {
        let lang = self.lang;
        let selected = &self.event_filter_categories;
        let all_target = weak.clone();
        let clear_target = weak.clone();
        let mut menu = v_flex()
            .id("event-filter-menu")
            .w_full()
            .min_w(px(0.))
            .gap_1()
            .p_2()
            .max_h(px(220.))
            .overflow_y_scroll()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("event-filter-select-all")
                            .ghost()
                            .compact()
                            .text_xs()
                            .label(tr(lang, "eventFilterSelectAll").to_string())
                            .on_click(move |_, _, cx| {
                                let target = all_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.select_all_event_categories();
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        Button::new("event-filter-clear")
                            .ghost()
                            .compact()
                            .text_xs()
                            .label(tr(lang, "eventFilterClear").to_string())
                            .on_click(move |_, _, cx| {
                                let target = clear_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.clear_event_categories();
                                    cx.notify();
                                });
                            }),
                    ),
            );
        for option in categories {
            let checked = selected.contains(&option.category);
            let target = weak.clone();
            let category = option.category.clone();
            menu = menu.child(
                h_flex()
                    .w_full()
                    .min_w(px(0.))
                    .items_center()
                    .gap_2()
                    .child(
                        Checkbox::new(SharedString::from(format!(
                            "event-filter-{}",
                            option.category
                        )))
                        .checked(checked)
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let target = target.clone();
                            let category = category.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.toggle_event_category(&category);
                                cx.notify();
                            });
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_xs()
                            .child(event_category_label(lang, &option.category)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(option.count.to_string()),
                    ),
            );
        }
        menu.into_any_element()
    }

    /// 日志页脚：还有更多时给「加载更多」按钮，否则给「没有更多」。
    fn event_log_footer(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        if self.events_has_more {
            let target = weak.clone();
            return h_flex()
                .w_full()
                .justify_center()
                .pt_1()
                .child(
                    Button::new("events-load-more")
                        .outline()
                        .compact()
                        .label(tr(self.lang, "eventsLoadMore").to_string())
                        .on_click(move |_, _, cx| {
                            let target = target.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.load_more_events();
                                cx.notify();
                            });
                        }),
                )
                .into_any_element();
        }
        h_flex()
            .w_full()
            .justify_center()
            .pt_1()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "eventsNoMore")),
            )
            .into_any_element()
    }

    /// 面板标题栏的两个页签用 gpui-kit 的 TabBar / Tab（ADR-207）：tab 语义、
    /// 焦点环与方向键切换由组件负责；内联与全屏层各用一份独立 id，状态不串。
    fn task_console_tabs(&self, weak: WeakEntity<Self>, scope: &'static str) -> AnyElement {
        let lang = self.lang;
        let tabs = [
            (TaskTab::Detail, tr(lang, "taskDetailTitle")),
            (TaskTab::Events, tr(lang, "taskEventsTitle")),
        ];
        let selected_index = tabs
            .iter()
            .position(|(tab, _)| *tab == self.task_pane.tab)
            .unwrap_or(0);
        TabBar::new(if scope == "fullscreen" {
            "task-fullscreen-tabs"
        } else {
            "task-tabs"
        })
        .segmented()
        .small()
        .selected_index(selected_index)
        .children(tabs.iter().map(|(_, label)| Tab::new().label(*label)))
        .on_click(move |index, _window, app| {
            let Some((tab, _)) = tabs.get(*index) else {
                return;
            };
            let tab = *tab;
            let target = weak.clone();
            let _ = target.update(app, |this, cx| {
                if this.task_pane.tab != tab {
                    this.task_pane.tab = tab;
                    this.events_scroll = ScrollHandle::default();
                    this.task_panel_scroll = ScrollHandle::default();
                }
                if tab == TaskTab::Events {
                    this.maybe_auto_translate_reasoning(cx);
                }
                cx.notify();
            });
        })
        .into_any_element()
    }

    /// 全屏查看：任务详情 / 任务日志盖满整窗，标题栏页签与「在新窗口中打开」仍在，
    /// 右上角换成关闭（ADR-121，形状同结果 / 事件明细的全屏层）。
    pub(crate) fn task_panel_fullscreen_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some(task) = self
            .selected_task
            .as_deref()
            .and_then(|id| self.data.tasks.iter().find(|task| task.task_id == id))
        else {
            return div().into_any_element();
        };
        let mut overlay = v_flex().size_full().min_w(px(0.)).min_h(px(0.)).child(
            div()
                .w_full()
                .min_w(px(0.))
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(self.task_panel_header(weak.clone(), "fullscreen")),
        );
        if let Some(alert) = self.reasoning_translation_alert("fullscreen") {
            overlay = overlay.child(div().w_full().min_w(px(0.)).px_4().pt_3().child(alert));
        }
        overlay = overlay.child(
            // 外面必须是 flex 盒：`div()` 是 block，`flex_1` 在 block 里不
            // 生效，内容会按高度撑开、`overflow_y_scroll` 永不触发。
            v_flex()
                .relative()
                .flex_1()
                .min_h(px(0.))
                .child(
                    div()
                        .id("task-panel-fullscreen-body")
                        .flex_1()
                        .min_h(px(0.))
                        .min_w(px(0.))
                        .w_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.task_panel_scroll)
                        .p_4()
                        .child(self.task_console_body(theme, weak, task, &self.task_panel_scroll)),
                )
                // `overflow_y_scroll` 只裁不画，常显的滚动条作为兄弟节点
                // 叠在这个视口右沿，位置由 handle 的 bounds 决定。
                .child(Scrollbar::vertical(&self.task_panel_scroll).mode(ScrollbarMode::Always)),
        );
        div()
            .id("task-panel-fullscreen")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme.background)
            .child(overlay)
            .into_any_element()
    }

    /// One log line, expandable. The header is the timeline row and the only
    /// hit area that toggles the card; the detail below it is ordinary reading
    /// surface, so selecting text or changing tabs there never collapses it.
    pub(crate) fn event_card(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        event: &EventMeta,
        viewport: &ScrollHandle,
    ) -> Stateful<Div> {
        let open = self.event_is_expanded(event);
        let event_id = event.event_id.clone();
        let target = weak.clone();

        let mut card = v_flex()
            .id(SharedString::from(format!("event-{event_id}")))
            .gap_1()
            // 同 ADR-049：`min-width: auto` 让这一行按 URL 的宽度撑开，外层再怎么
            // `overflow` 也只能硬切。链上每一层都要允许缩到 0。
            .min_w(px(0.))
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(if open { theme.primary } else { theme.border })
            .child({
                // 时间 / 分类 / 标题 / 展开按钮在同一行（ADR-154）；`source` 恒为
                // `agent`，不再占一列。整行是展开 / 折叠的唯一命中区（ADR-223）：
                // 明细在标题行外，点页签、表格或原始文本不会误收起卡片。
                let mut header = h_flex()
                    .id(SharedString::from(format!("event-header-{event_id}")))
                    .w_full()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(clock_of(&event.timestamp)),
                    )
                    .child(event_category_badge(theme, &event.category))
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .min_w(px(0.))
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(event.title.clone()),
                    );
                if open {
                    header = header.child(self.event_card_buttons(weak.clone(), event_id.clone()));
                }
                // 行内的全屏 / 新窗口按钮各自 stop_propagation，点它们不会折叠；
                // 标题行其余位置才切换明细。
                header.click(theme, move |_, _, app| {
                    let event_id = event_id.clone();
                    let _ = target.update(app, |this, cx| {
                        this.toggle_event_detail(event_id);
                        cx.notify();
                    });
                })
            });

        if open {
            card = card.child(self.event_detail(weak.clone(), theme, event, false, Some(viewport)));
        }

        card
    }

    /// The two enlarge buttons on an open card: fullscreen here, a new window
    /// there (`eventFullscreen` / `eventOpenInNewTab`). They sit on the card's
    /// title row, past the middle-ellipsis title, and stop the click so opening
    /// them does not also collapse the card.
    fn event_card_buttons(&self, weak: WeakEntity<Shell>, event_id: String) -> AnyElement {
        let lang = self.lang;
        let full_target = weak.clone();
        let window_target = weak;
        let full_id = event_id.clone();
        let window_id = event_id;
        h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                Button::new(SharedString::from(format!("event-fullscreen-{full_id}")))
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::Maximize)
                    .tooltip(tr(lang, "eventFullscreen"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let target = full_target.clone();
                        let full_id = full_id.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.open_event_fullscreen(full_id);
                            cx.notify();
                        });
                    }),
            )
            .child(
                Button::new(SharedString::from(format!("event-window-{window_id}")))
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::ExternalLink)
                    .tooltip(tr(lang, "eventOpenInNewTab"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let target = window_target.clone();
                        let window_id = window_id.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.open_event_window(&window_id, cx);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }
}
