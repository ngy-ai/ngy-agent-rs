//! The task console: sessions on the left, the chosen session's tasks in the
//! middle, and that task's event log on the right.
//!
//! The log is read on click, not on load (ADR-016): a session's events are the
//! largest thing in the database and the page shows one task at a time.

use crate::*;

impl Shell {
    /// The console, three columns: every conversation, the selected one's turns,
    /// and the selected turn's log. They are three different questions ("what
    /// have I run", "what happened in this conversation", "what happened in this
    /// turn"), so they stack side by side rather than as tabs.
    ///
    /// The log is read when a turn is clicked, not up front: 7,681 event lines is
    /// 2 MB of metadata for a page that shows one turn at a time.
    pub(crate) fn tasks_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();

        // A workspace-scoped console shows that folder's conversations only. The
        // source compares `workspace_id or ""` against the scope, so a session
        // with no workspace never matches (`ensureWorkspaceSession`).
        let mut sessions: Vec<&Session> = self
            .data
            .sessions
            .iter()
            .filter(|session| match self.workspace_scope.as_deref() {
                None => true,
                Some(scope) => session.workspace_id.as_deref() == Some(scope),
            })
            .collect();
        sessions.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));

        let mut session_column = v_flex()
            .id("console-sessions")
            .w(px(SESSION_PANE_WIDTH))
            .h_full()
            .gap_1()
            .p_3()
            .border_r_1()
            .border_color(theme.border)
            .overflow_y_scroll()
            .child(pane_title(theme, tr(self.lang, "overviewStatSessions"), sessions.len()));

        // The scope is a filter, and a filter the user cannot see is a trap: the
        // chip names the folder and clears it on click.
        if let Some(label) = self.scope_label() {
            let target = weak.clone();
            session_column = session_column.child(
                h_flex()
                    .id("clear-workspace-scope")
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.primary)
                    .cursor_pointer()
                    .child(
                        div()
                            .text_xs()
                            .text_ellipsis()
                            .pr_4()
                            .child(trf(self.lang, "guiWorkspaceLabel", &[&label])),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("×"),
                    )
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.workspace_scope = None;
                            cx.notify();
                        });
                    }),
            );
        }
        if sessions.is_empty() {
            let hint = if self.workspace_scope.is_some() {
                tr(self.lang, "guiWorkspaceNoSessions")
            } else {
                tr(self.lang, "guiNoSessions")
            };
            session_column = session_column.child(empty_note(theme, hint));
        }
        for session in &sessions {
            let id = session.session_id.clone();
            let selected = self.selected_session.as_deref() == Some(id.as_str());
            let target = weak.clone();
            session_column = session_column.child(
                row(theme, selected)
                    .id(SharedString::from(format!("session-{id}")))
                    .child(
                        div()
                            .text_sm()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .pr_4()
                            .child(session_title(session, self.lang)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(trf(
                                self.lang,
                                "sessionRounds",
                                &[&session.task_count.to_string(), &date_of(&session.updated_at)],
                            )),
                    )
                    .click(theme, move |_, _, app| {
                        let id = id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.selected_session = Some(id);
                            clear_task_selection(this);
                            cx.notify();
                        });
                    }),
            );
        }

        let tasks = self.session_tasks();
        let mut task_column = v_flex()
            .id("console-tasks")
            .w(px(TASK_PANE_WIDTH))
            .h_full()
            .gap_1()
            .p_3()
            .border_r_1()
            .border_color(theme.border)
            .overflow_y_scroll()
            .track_scroll(&self.tasks_scroll)
            .child(pane_title(theme, tr(self.lang, "guiConversation"), tasks.len()));
        if tasks.is_empty() {
            task_column = task_column.child(empty_note(theme, tr(self.lang, "guiSessionNoMessages")));
        }
        for task in &tasks {
            let id = task.task_id.clone();
            let selected = self.selected_task.as_deref() == Some(id.as_str());
            let dot = match task.status.as_str() {
                "success" => theme.success,
                "failed" => theme.danger,
                "running" | "waiting" => theme.info,
                _ => theme.muted_foreground,
            };
            let target = weak.clone();
            task_column = task_column.child(
                row(theme, selected)
                    .id(SharedString::from(format!("task-{id}")))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(dot))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(task.status.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(trf(
                                        self.lang,
                                        "guiEventCount",
                                        &[&task.event_count.to_string()],
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_ellipsis()
                            .pr_4()
                            .child(shorten(&task.query, 80)),
                    )
                    .click(theme, move |_, _, app| {
                        let id = id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.select_task(id);
                            cx.notify();
                        });
                    }),
            );
        }

        let selected_task = self
            .selected_task
            .as_deref()
            .and_then(|id| self.data.tasks.iter().find(|task| task.task_id == id));

        let mut event_column = v_flex()
            .id("console-events")
            .flex_1()
            // 日志栏是这一行里唯一的弹性列，而它的内容（整条 URL）没有可断的位置：
            // 不放开 min-width，`flex_1` 会被 min-content 顶宽，把整页撑出窗口（ADR-056）。
            .min_w(px(0.))
            .h_full()
            .gap_1()
            .p_3()
            .overflow_y_scroll()
            .track_scroll(&self.events_scroll);
        match selected_task {
            None => {
                event_column =
                    event_column.child(empty_note(theme, tr(self.lang, "guiPickConversationHint")));
            }
            Some(task) => {
                event_column = event_column
                    .child(pane_title(
                        theme,
                        tr(self.lang, "guiExecutionLog"),
                        self.events.len(),
                    ))
                    .child(div().pb_2().text_sm().child(shorten(&task.query, 120)));
                if self.events.is_empty() {
                    event_column =
                        event_column.child(empty_note(theme, tr(self.lang, "guiRoundNoEvents")));
                }
                for event in &self.events {
                    event_column = event_column.child(event_row(theme, event));
                }
            }
        }

        h_flex()
            .flex_1()
            .gap_0()
            .child(session_column)
            .child(task_column)
            .child(event_column)
            .into_any_element()
    }
}
