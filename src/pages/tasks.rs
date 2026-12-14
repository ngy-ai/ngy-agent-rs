//! The task console, three columns: workspaces and their conversations on the
//! left, a searchable task list with a composer underneath in the middle, and the
//! selected turn's log with per-event detail on the right.
//!
//! The log is read on click, not on load (ADR-016); an event's payload is read
//! when its row is expanded, for the same reason — the `data` column is a whole
//! tool result or model response and adds up to megabytes per task. The composer
//! cannot send: this window has no executor, so the button explains instead of
//! firing (ADR-041's rule for tasks).

use std::rc::Rc;

use crate::*;

/// `TASK_PAGE_SIZE` from `App.jsx`: twelve turns per page.
const TASK_PAGE_SIZE: usize = 12;

/// The pager writes the page straight back to the shell.
fn apply_task_page(shell: &mut Shell, page: usize) {
    shell.task_page = page;
}

/// A grouped list's section header: the name on the left, the count on the right.
/// `pane_title` does the same for a static title; a workspace name is data, not a
/// language-package key, so this one takes the string.
fn group_header(theme: &Theme, label: &str, count: usize) -> impl IntoElement {
    h_flex()
        .items_center()
        .justify_between()
        .pt_2()
        .pb_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(count.to_string()),
        )
}

/// One event's payload, split into lines so the pretty-printed JSON keeps its
/// shape. Each line wraps on its own, like the source editor's `wordWrap: "on"`.
fn payload_block(theme: &Theme, payload: &str) -> Div {
    let mut block = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_0()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted);
    for line in payload.split('\n') {
        let text = if line.is_empty() { " " } else { line };
        block = block.child(div().text_xs().min_w(px(0.)).child(text.to_string()));
    }
    block
}

impl Shell {
    /// The console, three columns side by side: conversations, turns, and one
    /// turn's log. They are three different questions ("what have I run", "what
    /// happened in this conversation", "what happened in this turn"), so they
    /// stack side by side rather than as tabs.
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

        let scoped = self.workspace_scope.is_some();
        let mut session_column = v_flex()
            .id("console-sessions")
            .w(px(SESSION_PANE_WIDTH))
            .h_full()
            .gap_1()
            .p_3()
            .border_r_1()
            .border_color(theme.border)
            .overflow_y_scroll()
            .child(pane_title(
                theme,
                tr(self.lang, "sessionTitle"),
                sessions.len(),
            ))
            .child(self.workspace_dropdown(weak.clone()));

        if sessions.is_empty() {
            let hint = if scoped {
                tr(self.lang, "guiWorkspaceNoSessions")
            } else {
                tr(self.lang, "guiNoSessions")
            };
            session_column = session_column.child(empty_note(theme, hint));
        } else if scoped {
            for session in &sessions {
                session_column = session_column.child(self.session_row(theme, weak.clone(), session));
            }
        } else {
            // Un-scoped, the source groups by workspace and leaves the sessions no
            // workspace owns under a "任务" group (`SessionTabs.jsx`).
            for workspace in &self.data.workspaces {
                let owned: Vec<&Session> = sessions
                    .iter()
                    .copied()
                    .filter(|session| {
                        session.workspace_id.as_deref() == Some(workspace.workspace_id.as_str())
                    })
                    .collect();
                if owned.is_empty() {
                    continue;
                }
                let name = if workspace.name.is_empty() {
                    workspace.workspace_id.clone()
                } else {
                    workspace.name.clone()
                };
                session_column = session_column
                    .child(group_header(theme, &name, owned.len()));
                for session in owned {
                    session_column =
                        session_column.child(self.session_row(theme, weak.clone(), session));
                }
            }
            let orphans: Vec<&Session> = sessions
                .iter()
                .copied()
                .filter(|session| session.workspace_id.is_none())
                .collect();
            if !orphans.is_empty() {
                session_column = session_column.child(group_header(
                    theme,
                    tr(self.lang, "taskGroupTitle"),
                    orphans.len(),
                ));
                for session in orphans {
                    session_column =
                        session_column.child(self.session_row(theme, weak.clone(), session));
                }
            }
        }

        // The middle column: the task list on top, the composer underneath.
        let task_needle = self.task_search.read(cx).value().to_string();
        let task_column = self.task_column(theme, weak.clone(), &task_needle);
        // 常显的竖直滚动条叠在任务列表自己的视口上（同工具页那条）：`Scrollbar` 读的是
        // handle 的 bounds，所以只要它是这个盒子的兄弟节点，位置就自动对。gpui 的
        // `overflow_y_scroll` 只裁不画，一页十二行在 800 高的窗口里本来就放不下，没有
        // 这条，下面几行看上去就是「没有了」。外面必须是 `v_flex`（`div()` 默认 block，
        // 里面的 `flex_1` 不起作用，列表会按内容撑高）。
        let task_pane = v_flex()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .child(task_column)
            .child(Scrollbar::vertical(&self.tasks_scroll).mode(ScrollbarMode::Always));
        let middle_column = v_flex()
            .id("console-middle")
            .w(px(TASK_PANE_WIDTH))
            .h_full()
            .border_r_1()
            .border_color(theme.border)
            .child(task_pane)
            .child(self.composer(theme, weak.clone()));

        let event_column = self.event_column(theme, weak.clone());

        // `min_h(px(0.))` 是这三列的滚动能不能成立的前提：flex 的默认 `min-height: auto`
        // 让这一行按最高的那一列撑开，于是三列的 `h_full()` 拿到的是「内容高度」而不是
        // 「窗口剩下的高度」，各自的 `overflow_y_scroll` 永远不触发——列表被页面下沿硬裁，
        // 滚不动也看不见滚动条（2026-12-14 实拍）。
        h_flex()
            .flex_1()
            .min_h(px(0.))
            .gap_0()
            .child(session_column)
            .child(middle_column)
            .child(event_column)
            .into_any_element()
    }

    /// One conversation row: the title on the left, the day it was last touched
    /// on the right. Selecting it also clears the turn and the log, and starts
    /// the task list on page one — a new session is a new question.
    ///
    /// 源的行是两行（标题一行、「{} 轮 · {}」一行，ADR-086）。窄栏里两行只放得下
    /// 六七个会话，而扫视时先要回答的是「有哪些会话」，轮数在中间栏任务列表的
    /// 标题上就有；日期贴右端后与参考的会话历史列表同形（ADR-088）。
    /// 行本身不带框、比表格密度更紧（`bare_row`，ADR-089）：一条会话就是一列文字。
    fn session_row(&self, theme: &Theme, weak: WeakEntity<Self>, session: &Session) -> Stateful<Div> {
        let id = session.session_id.clone();
        let selected = self.selected_session.as_deref() == Some(id.as_str());
        let target = weak;
        bare_row(theme, selected)
            .id(SharedString::from(format!("session-{id}")))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    // `min_w(px(0.))` 让省略号真的出现：这一行是 `flex` 子项，默认
                    // `min-width: auto` 会按标题的整行宽度撑开（ADR-049/056）。
                    .min_w(px(0.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_sm()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(session_title(session, self.lang)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(date_of(&session.updated_at)),
                    ),
            )
            .click(theme, move |_, _, app| {
                let id = id.clone();
                let _ = target.update(app, |this, cx| {
                    this.selected_session = Some(id);
                    this.task_page = 1;
                    clear_task_selection(this);
                    cx.notify();
                });
            })
    }

    /// The workspace filter: "查看全部" plus one entry per workspace. It lives in
    /// the console so the folder can be picked here, not only from the overview.
    fn workspace_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let mut options: Vec<SelectOption> = Vec::new();
        {
            let target = weak.clone();
            options.push(SelectOption {
                label: tr(lang, "workspaceScopeClear").to_string(),
                active: self.workspace_scope.is_none(),
                pick: Rc::new(move |_, _, cx| {
                    let _ = target.update(cx, |this, cx| {
                        this.workspace_scope = None;
                        this.task_page = 1;
                        cx.notify();
                    });
                }),
            });
        }
        for workspace in &self.data.workspaces {
            let target = weak.clone();
            let id = workspace.workspace_id.clone();
            let label = if workspace.name.is_empty() {
                workspace.workspace_id.clone()
            } else {
                workspace.name.clone()
            };
            let active = self.workspace_scope.as_deref() == Some(id.as_str());
            options.push(SelectOption {
                label,
                active,
                pick: Rc::new(move |_, _, cx| {
                    let id = id.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.workspace_scope = Some(id);
                        this.task_page = 1;
                        cx.notify();
                    });
                }),
            });
        }
        let label = match self.scope_label() {
            Some(name) => trf(lang, "guiWorkspaceLabel", &[&name]),
            None => tr(lang, "workspaceGroupTitle").to_string(),
        };
        dropdown_button("console-workspace-scope", label, options, Anchor::TopLeft)
    }

    /// The turn list: a search box over the five columns the source searches, then
    /// twelve turns per page, oldest first.
    fn task_column(&self, theme: &Theme, weak: WeakEntity<Self>, needle: &str) -> Stateful<Div> {
        let mut tasks: Vec<&Task> = self
            .session_tasks()
            .into_iter()
            .filter(|task| task_matches(needle, task))
            .collect();
        // Oldest first, like the source: a turn created now lands at the bottom.
        tasks.sort_by(|left, right| left.created_at.cmp(&right.created_at));

        let total_pages = tasks.len().div_ceil(TASK_PAGE_SIZE).max(1);
        let page = self.task_page.min(total_pages);
        let start = (page - 1) * TASK_PAGE_SIZE;
        let end = (start + TASK_PAGE_SIZE).min(tasks.len());
        let visible = &tasks[start..end];

        let mut column = v_flex()
            .id("console-tasks")
            .flex_1()
            .min_h(px(0.))
            .gap_1()
            .p_3()
            .overflow_y_scroll()
            .track_scroll(&self.tasks_scroll)
            .child(pane_title(theme, tr(self.lang, "taskListTitle"), tasks.len()))
            .child(div().w_full().child(Input::new(&self.task_search).cleanable(true)));

        if visible.is_empty() {
            column = column.child(empty_note(theme, tr(self.lang, "taskNoTasks")));
        }
        for task in visible {
            column = column.child(self.task_row(theme, weak.clone(), task));
        }
        if total_pages > 1 {
            column = column.child(pager(
                theme,
                weak,
                "task",
                page,
                total_pages,
                self.lang,
                apply_task_page,
            ));
        }
        column
    }

    /// One turn. Its meta line carries the status badge, the created time, the
    /// model (or provider), the event count, and the 「编辑」 action that fills
    /// the composer (`TaskRowActions` in the source).
    fn task_row(&self, theme: &Theme, weak: WeakEntity<Self>, task: &Task) -> Stateful<Div> {
        let id = task.task_id.clone();
        let selected = self.selected_task.as_deref() == Some(id.as_str());
        let model = match task.model_name.as_deref() {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => task.provider.clone(),
        };
        let edit_id = id.clone();
        let edit_target = weak.clone();
        let select_target = weak;

        row(theme, selected)
            .id(SharedString::from(format!("task-{id}")))
            .child(
                div()
                    .text_sm()
                    .text_ellipsis()
                    .pr_4()
                    .child(shorten(&task.query, 90)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(status_badge(
                        theme,
                        task_status_label(&task.status, self.lang),
                        task_status_color(theme, &task.status),
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(stamp_of(&task.created_at)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(if model.is_empty() {
                                "-".to_string()
                            } else {
                                model
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(trf(
                                self.lang,
                                "taskEventCountPrefix",
                                &[&task.event_count.to_string()],
                            )),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "scheduleEdit"), false)
                            .id(SharedString::from(format!("edit-task-{edit_id}")))
                            .click(theme, move |_, window, app| {
                                app.stop_propagation();
                                let edit_id = edit_id.clone();
                                let _ = edit_target.update(app, |this, cx| {
                                    this.edit_composer_task(edit_id, window, cx);
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .click(theme, move |_, _, app| {
                let id = id.clone();
                let _ = select_target.update(app, |this, cx| {
                    this.select_task(id);
                    cx.notify();
                });
            })
    }

    /// The log of the selected turn, with each event expandable to its payload.
    fn event_column(&self, theme: &Theme, weak: WeakEntity<Self>) -> Stateful<Div> {
        let selected_task = self
            .selected_task
            .as_deref()
            .and_then(|id| self.data.tasks.iter().find(|task| task.task_id == id));

        let mut column = v_flex()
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
                column = column.child(empty_note(theme, tr(self.lang, "guiPickConversationHint")));
            }
            Some(task) => {
                column = column
                    .child(pane_title(
                        theme,
                        tr(self.lang, "guiExecutionLog"),
                        self.events.len(),
                    ))
                    .child(div().pb_2().text_sm().child(shorten(&task.query, 120)));
                if self.events.is_empty() {
                    column = column.child(empty_note(theme, tr(self.lang, "guiRoundNoEvents")));
                }
                for event in &self.events {
                    column = column.child(self.event_card(theme, weak.clone(), event));
                }
            }
        }
        column
    }

    /// One log line, expandable. The header is the timeline row; expanding it
    /// reads the payload and shows it pretty-printed underneath.
    fn event_card(&self, theme: &Theme, weak: WeakEntity<Self>, event: &EventMeta) -> Stateful<Div> {
        let open = self.open_event.as_deref() == Some(event.event_id.as_str());
        let event_id = event.event_id.clone();
        let target = weak;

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
                div()
                    .text_sm()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .pr_2()
                    .child(event.title.clone()),
            );

        if open {
            let payload = self
                .event_data
                .as_deref()
                .map(|data| dao_rs::event_payload(&event.category, data))
                .unwrap_or_default();
            card = card.child(payload_block(theme, &payload));
        }

        card.click(theme, move |_, _, app| {
            let event_id = event_id.clone();
            let _ = target.update(app, |this, cx| {
                this.toggle_event_detail(event_id);
                cx.notify();
            });
        })
    }

    /// The task window under the list. It has no executor, so the send button
    /// explains instead of firing; editing a turn pre-fills it and titles it
    /// 「编辑任务」 (`TaskComposer.jsx`).
    fn composer(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let editing = self.composer_editing.is_some();
        let title = if editing {
            tr(lang, "taskComposerEditTitle")
        } else {
            tr(lang, "taskComposerTitle")
        };

        let mut toolbar = h_flex().gap_2().items_center().flex_wrap();
        if !self.data.agents.is_empty() {
            toolbar = toolbar.child(self.agent_dropdown(weak.clone()));
        }
        if !self.data.models.is_empty() {
            toolbar = toolbar.child(self.model_dropdown(weak.clone()));
        }
        toolbar = toolbar.child(self.permission_dropdown(weak.clone()));

        let send_target = weak.clone();
        let cancel_target = weak;

        let mut composer = v_flex()
            .id("console-composer")
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_sm().child(title))
                    .child(if editing {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "composerEditNotice"))
                    } else {
                        div()
                    }),
            )
            .child(Textarea::new(&self.composer_query).h(px(80.)))
            .child(toolbar);

        if let Some(error) = &self.composer_error {
            composer = composer.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        let mut buttons = h_flex().gap_2().child(
            action_button(theme, tr(lang, "taskFormCreate"), false)
                .id("composer-send")
                .click(theme, move |_, _, app| {
                    let _ = send_target.update(app, |this, cx| {
                        this.send_composer();
                        cx.notify();
                    });
                }),
        );
        if editing {
            buttons = buttons.child(
                action_button(theme, tr(lang, "taskComposerEditCancel"), false)
                    .id("composer-cancel-edit")
                    .click(theme, move |_, window, app| {
                        app.stop_propagation();
                        let _ = cancel_target.update(app, |this, cx| {
                            this.cancel_composer_edit(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        composer = composer.child(buttons);
        composer.into_any_element()
    }

    /// The composer's agent picker. The current value is the selected agent, or
    /// the first one when nothing was picked — the source's `effectiveAgentId`.
    fn agent_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let options: Vec<SelectOption> = self
            .data
            .agents
            .iter()
            .map(|agent| {
                let target = weak.clone();
                let id = agent.agent_id.clone();
                let label = if agent.name.is_empty() {
                    agent.agent_id.clone()
                } else {
                    agent.name.clone()
                };
                SelectOption {
                    label: label.clone(),
                    active: self.composer_agent.as_deref() == Some(id.as_str()),
                    pick: Rc::new(move |_, _, cx| {
                        let id = id.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.composer_agent = Some(id);
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();
        let label = self
            .effective_agent_name()
            .unwrap_or_else(|| tr(lang, "taskFormAgent").to_string());
        dropdown_button("composer-agent", label, options, Anchor::TopLeft)
    }

    /// The composer's model picker, same shape: the selected model or the first.
    fn model_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let options: Vec<SelectOption> = self
            .data
            .models
            .iter()
            .map(|model| {
                let target = weak.clone();
                let id = model.model_id.clone();
                let label = if model.name.is_empty() {
                    model.model_id.clone()
                } else {
                    model.name.clone()
                };
                SelectOption {
                    label: label.clone(),
                    active: self.composer_model.as_deref() == Some(id.as_str()),
                    pick: Rc::new(move |_, _, cx| {
                        let id = id.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.composer_model = Some(id);
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();
        let label = self
            .effective_model_name()
            .unwrap_or_else(|| tr(lang, "taskFormModel").to_string());
        dropdown_button("composer-model", label, options, Anchor::TopLeft)
    }

    /// The composer's confirmation-mode picker: "follow the global setting" plus
    /// the three modes, empty meaning the global one.
    fn permission_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let mut options: Vec<SelectOption> = Vec::new();
        {
            let target = weak.clone();
            options.push(SelectOption {
                label: tr(lang, "taskFormPermissionGlobal").to_string(),
                active: self.composer_permission.is_none(),
                pick: Rc::new(move |_, _, cx| {
                    let _ = target.update(cx, |this, cx| {
                        this.composer_permission = None;
                        cx.notify();
                    });
                }),
            });
        }
        for mode in dao_rs::PERMISSION_MODES {
            let target = weak.clone();
            let picked = mode.to_string();
            options.push(SelectOption {
                label: permission_mode_label(mode, lang),
                active: self.composer_permission.as_deref() == Some(mode),
                pick: Rc::new(move |_, _, cx| {
                    let picked = picked.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.composer_permission = Some(picked);
                        cx.notify();
                    });
                }),
            });
        }
        let label = match self.composer_permission.as_deref() {
            Some(mode) => permission_mode_label(mode, lang),
            None => tr(lang, "taskFormPermissionGlobal").to_string(),
        };
        dropdown_button("composer-permission", label, options, Anchor::TopLeft)
    }

    /// The agent the picker shows: the selected one, or the first when nothing was
    /// picked (the source's `effectiveAgentId`).
    fn effective_agent_name(&self) -> Option<String> {
        let id = self
            .composer_agent
            .as_deref()
            .or_else(|| self.data.agents.first().map(|agent| agent.agent_id.as_str()))?;
        self.data
            .agents
            .iter()
            .find(|agent| agent.agent_id == id)
            .map(|agent| {
                if agent.name.is_empty() {
                    agent.agent_id.clone()
                } else {
                    agent.name.clone()
                }
            })
    }

    /// The model the picker shows, same rule as `effective_agent_name`.
    fn effective_model_name(&self) -> Option<String> {
        let id = self
            .composer_model
            .as_deref()
            .or_else(|| self.data.models.first().map(|model| model.model_id.as_str()))?;
        self.data
            .models
            .iter()
            .find(|model| model.model_id == id)
            .map(|model| {
                if model.name.is_empty() {
                    model.model_id.clone()
                } else {
                    model.name.clone()
                }
            })
    }
}
