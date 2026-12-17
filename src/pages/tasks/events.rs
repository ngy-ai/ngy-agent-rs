//! The log column: one turn's events, each expandable to its detail.
//!
//! An expanded event shows the three views the source's `EventDetail.jsx`
//! offers — 深度思考 (only when the turn carries one), 友好展示, 原始文本 —
//! plus the two ways to open it bigger: 全屏查看 (a window-level overlay,
//! ADR-084's shape) and 在新窗口打开 (a second, chrome-less window rendering
//! the same detail). The friendly view itself is built in `crate::events`,
//! the port of `friendlyEvent.js`.

use crate::*;

impl Shell {
    /// 展开在任务项下边的任务详情 / 任务日志面板（ADR-121）。原第三列合并进来，
    /// 所以这里没有自己的滚动体：外层任务列表列负责滚动，面板跟着行一起展开。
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
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted.opacity(0.15))
            .child(self.task_panel_header(theme, weak.clone(), "inline"));
        if !self.task_pane.todos.is_empty() {
            panel = panel.child(self.todo_panel(theme, weak.clone()));
        }
        if !self.task_pane.board.is_empty() {
            panel = panel.child(self.task_board_panel(theme));
        }
        panel
            .child(self.task_console_body(theme, weak, task))
            .into_any_element()
    }

    /// 面板标题栏：页签在左，右侧是「全屏」与「在新窗口中打开」两枚图标按钮；
    /// 全屏层自己的标题栏把全屏按钮换成关闭按钮（ADR-121）。
    fn task_panel_header(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        scope: &'static str,
    ) -> AnyElement {
        let lang = self.lang;
        let mut right = h_flex().items_center().gap_1().flex_shrink_0();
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
            .child(self.task_console_tabs(theme, weak, scope))
            .child(div().flex_1())
            .child(right)
            .into_any_element()
    }

    fn task_console_body(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        task: &Task,
    ) -> AnyElement {
        match self.task_pane.tab {
            TaskTab::Detail => self.task_detail_body(theme, weak, task),
            TaskTab::Events => {
                let mut body = v_flex()
                    .w_full()
                    .min_w(px(0.))
                    .gap_1()
                    .child(pane_title(
                        theme,
                        tr(self.lang, "guiExecutionLog"),
                        self.events.len(),
                    ))
                    .child(
                        div()
                            .pb_2()
                            .text_sm()
                            .min_w(px(0.))
                            .child(shorten(&task.query, 120)),
                    );
                if self.events.is_empty() {
                    body = body.child(empty_note(theme, tr(self.lang, "guiRoundNoEvents")));
                }
                for event in &self.events {
                    body = body.child(self.event_card(theme, weak.clone(), event));
                }
                body.into_any_element()
            }
        }
    }

    fn task_console_tabs(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        scope: &'static str,
    ) -> AnyElement {
        let lang = self.lang;
        let (detail_id, events_id) = if scope == "fullscreen" {
            ("task-fullscreen-tab-detail", "task-fullscreen-tab-events")
        } else {
            ("task-tab-detail", "task-tab-events")
        };
        h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(console_tab(
                theme,
                weak.clone(),
                detail_id,
                tr(lang, "taskDetailTitle"),
                self.task_pane.tab == TaskTab::Detail,
                TaskTab::Detail,
            ))
            .child(console_tab(
                theme,
                weak,
                events_id,
                tr(lang, "taskEventsTitle"),
                self.task_pane.tab == TaskTab::Events,
                TaskTab::Events,
            ))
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
        div()
            .id("task-panel-fullscreen")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme.background)
            .child(
                v_flex()
                    .size_full()
                    .min_w(px(0.))
                    .min_h(px(0.))
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.))
                            .px_4()
                            .py_2()
                            .border_b_1()
                            .border_color(theme.border)
                            .child(self.task_panel_header(theme, weak.clone(), "fullscreen")),
                    )
                    .child(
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
                                    .child(self.task_console_body(theme, weak, task)),
                            )
                            // `overflow_y_scroll` 只裁不画，常显的滚动条作为兄弟节点
                            // 叠在这个视口右沿，位置由 handle 的 bounds 决定。
                            .child(
                                Scrollbar::vertical(&self.task_panel_scroll)
                                    .mode(ScrollbarMode::Always),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// One log line, expandable. The header is the timeline row; expanding it
    /// reads the payload and shows the view the detail tabs point at.
    pub(crate) fn event_card(&self, theme: &Theme, weak: WeakEntity<Self>, event: &EventMeta) -> Stateful<Div> {
        let open = self.open_event.as_deref() == Some(event.event_id.as_str());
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
                // `agent`，不再占一列。
                let mut row = h_flex()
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
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_1()
                            .rounded_sm()
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(event.category.clone()),
                    )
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
                    row = row.child(self.event_card_buttons(weak.clone(), event_id.clone()));
                }
                row
            });

        if open {
            card = card.child(self.event_detail(weak.clone(), theme, event, false));
        }

        card.click(theme, move |_, _, app| {
            let event_id = event_id.clone();
            let _ = target.update(app, |this, cx| {
                this.toggle_event_detail(event_id);
                cx.notify();
            });
        })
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

fn console_tab(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    id: &'static str,
    label: &'static str,
    active: bool,
    tab: TaskTab,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if active { theme.primary } else { theme.border })
        .when(active, |this| this.bg(theme.primary.opacity(0.12)))
        .text_xs()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            theme.primary
        } else {
            theme.muted_foreground
        })
        .cursor_pointer()
        .child(label)
        .click(theme, move |_, _, app| {
            let target = weak.clone();
            let _ = target.update(app, |this, cx| {
                if this.task_pane.tab != tab {
                    this.task_pane.tab = tab;
                    this.events_scroll = ScrollHandle::default();
                    this.task_panel_scroll = ScrollHandle::default();
                }
                cx.notify();
            });
        })
}
