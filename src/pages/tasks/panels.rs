//! The two boards above the task-detail tabs: the turn's plan (`TodoPanel.jsx`)
//! and its conversation's task board (`TaskBoardPanel.jsx`).
//!
//! Both read the same row shapes the route returned and derive their progress
//! and ordering at paint time. The task board's `ready` / `blocked_by_subjects`
//! / `owner_name` were resolved by `dao-rs` when the pane was refreshed.

use crate::*;
use gpui_kit::component::tooltip::Tooltip;

const PANEL_LIST_MAX_HEIGHT: f32 = 200.0;

impl Shell {
    /// The turn's plan: a collapsible list of todo items with a progress bar.
    /// Collapsed state survives task switches (the source keeps it in local
    /// storage); an empty plan draws nothing at all.
    pub(crate) fn todo_panel(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let todos = &self.task_pane.todos;
        if todos.is_empty() {
            return div().into_any_element();
        }
        let total = todos.len();
        let done = todos
            .iter()
            .filter(|item| json_field(item, "status") == "completed")
            .count();
        let percent = ((done as f64 / total as f64) * 100.0).round() as i32;
        let open = self.task_pane.todo_panel_open;
        let lang = self.lang;
        let toggle_target = weak.clone();
        let clear_target = weak;

        let mut panel = v_flex()
            .id("todo-panel")
            .aria_label(tr(lang, "todoPanelTitle"))
            .w_full()
            .min_w(px(0.))
            .gap_1()
            .pt_2()
            .border_t_1()
            .border_color(theme.border);

        panel = panel.child(
            h_flex()
                .id("todo-panel-toggle")
                .items_center()
                .justify_between()
                .gap_2()
                .w_full()
                .cursor_pointer()
                .aria_expanded(open)
                .tooltip(move |window, cx| {
                    let label = tr(
                        lang,
                        if open {
                            "detailSectionCollapse"
                        } else {
                            "detailSectionExpand"
                        },
                    );
                    Tooltip::element(move |_, _| div().child(label)).build(window, cx)
                })
                .rounded_md()
                .px_1()
                .py_1()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .min_w(px(0.))
                        .child(
                            Icon::new(if open {
                                gpui_kit::assets::IconName::ChevronDown
                            } else {
                                gpui_kit::assets::IconName::ChevronRight
                            })
                            .size(px(12.))
                            .text_color(theme.muted_foreground),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(tr(lang, "todoPanelTitle")),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{done}/{total}")),
                )
                .click(theme, move |_, _, app| {
                    let _ = toggle_target.update(app, |this, cx| {
                        this.task_pane.todo_panel_open = !this.task_pane.todo_panel_open;
                        save_ui_prefs(&this.ui_prefs());
                        cx.notify();
                    });
                }),
        );

        if open {
            let mut toolbar = h_flex()
                .w_full()
                .min_w(px(0.))
                .items_center()
                .gap_2()
                .px_1()
                .child(progress_bar(theme, percent));
            if done == total {
                let clear = clear_target;
                toolbar = toolbar.child(
                    Button::new("todo-panel-clear")
                        .ghost()
                        .compact()
                        .text_xs()
                        .label(tr(lang, "todoClear"))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let target = clear.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.clear_selected_task_todos();
                                cx.notify();
                            });
                        }),
                );
            }
            panel = panel.child(toolbar);

            let mut list = v_flex()
                .id("todo-panel-list")
                .w_full()
                .min_w(px(0.))
                .gap_1()
                .max_h(px(PANEL_LIST_MAX_HEIGHT))
                .tab_index(0)
                .overflow_y_scroll();
            for (index, item) in todos.iter().enumerate() {
                let content = json_string(item, "content");
                let status = json_field(item, "status");
                let completed = status == "completed";
                let in_progress = status == "in_progress";
                let status_label = if completed {
                    tr(lang, "todoStatusCompleted")
                } else if in_progress {
                    tr(lang, "todoStatusInProgress")
                } else {
                    tr(lang, "todoStatusPending")
                };
                list = list.child(
                    h_flex()
                        .id(SharedString::from(format!("todo-item-{index}")))
                        .tooltip(move |window, cx| {
                            Tooltip::element(move |_, _| div().child(status_label))
                                .build(window, cx)
                        })
                        .items_start()
                        .gap_2()
                        .min_w(px(0.))
                        .w_full()
                        .px_1()
                        .child(if completed {
                            Icon::new(gpui_kit::assets::IconName::Check)
                                .size(px(12.))
                                .text_color(theme.foreground)
                                .into_any_element()
                        } else if in_progress {
                            div()
                                .w(px(12.))
                                .h(px(18.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(px(6.)).rounded_full().bg(theme.primary))
                                .into_any_element()
                        } else {
                            div()
                                .w(px(12.))
                                .h(px(18.))
                                .flex_shrink_0()
                                .into_any_element()
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .whitespace_normal()
                                .text_xs()
                                .when(completed, |this| this.text_color(theme.muted_foreground))
                                .when(in_progress, |this| {
                                    this.text_color(theme.primary)
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .child(content),
                        ),
                );
            }
            panel = panel.child(list);
        }

        panel.into_any_element()
    }

    /// The conversation's task board: ready / in-progress first, blocked and
    /// finished after, each with its blocker or owner line.
    pub(crate) fn task_board_panel(&self, theme: &Theme) -> AnyElement {
        let board = &self.task_pane.board;
        if board.is_empty() {
            return div().into_any_element();
        }
        let lang = self.lang;
        let total = board.len();
        let done = board
            .iter()
            .filter(|item| item.status == "completed")
            .count();
        let percent = ((done as f64 / total as f64) * 100.0).round() as i32;
        let mut ordered: Vec<&dao_rs::BoardTaskView> = board.iter().collect();
        ordered.sort_by_key(|item| board_rank(item));

        let panel = v_flex()
            .id("task-board-panel")
            .aria_label(tr(lang, "taskBoardTitle"))
            .tooltip(move |window, cx| {
                let hint = tr(lang, "taskBoardHint");
                Tooltip::element(move |_, _| div().child(hint)).build(window, cx)
            })
            .w_full()
            .min_w(px(0.))
            .gap_1()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .w_full()
                    .px_1()
                    .py_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(tr(lang, "taskBoardTitle")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{done}/{total}")),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w(px(0.))
                    .px_1()
                    .child(progress_bar(theme, percent)),
            );

        let mut list = v_flex()
            .id("task-board-list")
            .w_full()
            .min_w(px(0.))
            .gap_1()
            .max_h(px(PANEL_LIST_MAX_HEIGHT))
            .overflow_y_scroll();
        for (index, item) in ordered.into_iter().enumerate() {
            let completed = item.status == "completed";
            let in_progress = item.status == "in_progress";
            let blocked = item.status == "pending" && !item.ready;
            let ready = item.status == "pending" && item.ready;
            let status_label = if completed {
                tr(lang, "todoStatusCompleted")
            } else if in_progress {
                tr(lang, "todoStatusInProgress")
            } else {
                tr(lang, "todoStatusPending")
            };
            let mut tip = item.description.clone();
            if !tip.is_empty() {
                tip.push_str("\n\n");
            }
            tip.push_str(status_label);

            let mut row = h_flex()
                .id(SharedString::from(format!("board-item-{index}")))
                .tooltip(move |window, cx| {
                    let tip = tip.clone();
                    Tooltip::element(move |_, _| div().child(tip.clone())).build(window, cx)
                })
                .items_start()
                .gap_2()
                .w_full()
                .min_w(px(0.))
                .px_1()
                .rounded_md()
                .child(match item.status.as_str() {
                    "completed" => Icon::new(gpui_kit::assets::IconName::Check)
                        .size(px(12.))
                        .text_color(theme.foreground)
                        .into_any_element(),
                    "in_progress" => div()
                        .w(px(12.))
                        .h(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(6.)).rounded_full().bg(theme.primary))
                        .into_any_element(),
                    _ => div()
                        .w(px(12.))
                        .h(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .size(px(6.))
                                .rounded_full()
                                .border_1()
                                .border_color(theme.muted_foreground),
                        )
                        .into_any_element(),
                });

            let mut body = v_flex().flex_1().min_w(px(0.)).gap_1().child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .whitespace_normal()
                    .text_xs()
                    .when(completed, |this| this.text_color(theme.muted_foreground))
                    .when(in_progress, |this| {
                        this.text_color(theme.primary)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(blocked, |this| this.text_color(theme.muted_foreground))
                    .child(item.subject.clone()),
            );
            if !completed {
                let mut meta = h_flex().items_center().flex_wrap().gap_1().min_w(px(0.));
                if in_progress {
                    meta = meta.child(status_badge(
                        theme,
                        tr(lang, "todoStatusInProgress"),
                        theme.info,
                    ));
                } else if blocked {
                    let names = blocked_names(item);
                    let label = if names.is_empty() {
                        tr(lang, "taskBoardBlocked").to_string()
                    } else {
                        format!("{}: {names}", tr(lang, "taskBoardBlocked"))
                    };
                    meta = meta.child(status_badge(theme, &label, theme.warning));
                } else if ready {
                    meta = meta.child(status_badge(
                        theme,
                        tr(lang, "taskBoardReady"),
                        theme.success,
                    ));
                }
                if !item.owner_name.is_empty() {
                    meta = meta.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(item.owner_name.clone()),
                    );
                }
                body = body.child(meta);
            }
            row = row.child(body);
            list = list.child(row);
        }

        panel.child(list).into_any_element()
    }
}

/// `rankOf`: in-progress first, ready pending, blocked pending, completed last.
fn board_rank(item: &dao_rs::BoardTaskView) -> u8 {
    match item.status.as_str() {
        "in_progress" => 0,
        "completed" => 3,
        "pending" if item.ready => 1,
        _ => 2,
    }
}

fn blocked_names(item: &dao_rs::BoardTaskView) -> String {
    if !item.blocked_by_subjects.is_empty() {
        item.blocked_by_subjects.join(", ")
    } else {
        item.incomplete_blockers.join(", ")
    }
}

fn progress_bar(theme: &Theme, percent: i32) -> Div {
    let fraction = percent.clamp(0, 100) as f32 / 100.0;
    div()
        .flex_1()
        .min_w(px(0.))
        .h(px(6.))
        .rounded_full()
        .bg(theme.muted)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(gpui_kit::relative(fraction))
                .rounded_full()
                .bg(theme.primary),
        )
}

fn json_field(item: &serde_json::Value, key: &str) -> String {
    item.get(key)
        .and_then(|value| value.as_str())
        .unwrap_or("pending")
        .to_string()
}

fn json_string(item: &serde_json::Value, key: &str) -> String {
    item.get(key)
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string()
}
