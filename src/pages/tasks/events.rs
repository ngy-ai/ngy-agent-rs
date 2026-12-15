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
    /// The right-hand panel (`TaskDetailPage`): 任务详情 / 任务日志 tabs over
    /// the todo and task-board panels, then the selected tab's scrolling body.
    /// With no turn selected there is only the pick-a-task hint.
    pub(crate) fn event_column(&self, theme: &Theme, weak: WeakEntity<Self>) -> Stateful<Div> {
        let selected_task = self
            .selected_task
            .as_deref()
            .and_then(|id| self.data.tasks.iter().find(|task| task.task_id == id));

        let mut column = v_flex()
            .id("console-events")
            .flex_1()
            // 右侧栏是这一行里唯一的弹性列，而它的内容（整条 URL）没有可断的位置：
            // 不放开 min-width，`flex_1` 会被 min-content 顶宽，把整页撑出窗口（ADR-056）。
            // 高度必须写 `h_full`：本仓库的 `h_flex()` 是 `items_center`（gpui-base 0.13
            // 的不对称设计），不是 stretch——不写高度，这一列会退化成内容高并被垂直
            // 居中，内容从任务台标题上方冒出去、底部又被窗口裁掉。
            .min_w(px(0.))
            .h_full()
            .gap_1()
            .p_3();

        let Some(task) = selected_task else {
            return column.child(empty_note(theme, tr(self.lang, "guiPickConversationHint")));
        };

        column = column.child(self.task_console_tabs(theme, weak.clone()));
        if !self.task_pane.todos.is_empty() {
            column = column.child(self.todo_panel(theme, weak.clone()));
        }
        if !self.task_pane.board.is_empty() {
            column = column.child(self.task_board_panel(theme));
        }

        let mut body = v_flex()
            .id("console-events-body")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .gap_1()
            .overflow_y_scroll()
            .track_scroll(&self.events_scroll);

        match self.task_pane.tab {
            TaskTab::Detail => {
                body = body.child(self.task_detail_body(theme, weak, task));
            }
            TaskTab::Events => {
                body = body
                    .child(pane_title(
                        theme,
                        tr(self.lang, "guiExecutionLog"),
                        self.events.len(),
                    ))
                    .child(div().pb_2().text_sm().min_w(px(0.)).child(shorten(&task.query, 120)));
                if self.events.is_empty() {
                    body = body.child(empty_note(theme, tr(self.lang, "guiRoundNoEvents")));
                }
                for event in &self.events {
                    body = body.child(self.event_card(theme, weak.clone(), event));
                }
            }
        }
        column.child(body)
    }

    fn task_console_tabs(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(console_tab(
                theme,
                weak.clone(),
                "task-tab-detail",
                tr(lang, "taskDetailTitle"),
                self.task_pane.tab == TaskTab::Detail,
                TaskTab::Detail,
            ))
            .child(console_tab(
                theme,
                weak,
                "task-tab-events",
                tr(lang, "taskEventsTitle"),
                self.task_pane.tab == TaskTab::Events,
                TaskTab::Events,
            ))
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
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(clock_of(&event.timestamp)),
                    )
                    .child(
                        div()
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
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(event.source.clone()),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.))
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .min_w(px(0.))
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(event.title.clone()),
                    )
                    .when(open, |this| {
                        this.child(self.event_card_buttons(weak.clone(), event_id.clone()))
                    }),
            );

        if open {
            card = card.child(self.event_detail(weak.clone(), theme, event));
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
                }
                cx.notify();
            });
        })
}
