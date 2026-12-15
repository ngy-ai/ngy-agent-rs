//! The turn list: search box, twelve turns per page, and each turn's
//! 「更多操作」 menu at the row's lower right (`TaskRowActions.jsx`).
//!
//! The source's menu has six entries. Copying the prompt and deleting work
//! here; editing fills the composer as before; re-running and reverting need the
//! checkpoint store the window cannot read and explain instead (ADR-100);
//! forking — a pure database copy — is ported through
//! `dao_rs::Store::fork_session_through_task`.

use super::runtime::task_running_status;
use super::{TASK_PAGE_SIZE, apply_task_page};
use crate::*;

/// Statuses whose turn is still being written: the source disables edit, rerun,
/// fork and revert for them (copy and delete stay available).
fn in_flight(status: &str) -> bool {
    task_running_status(status)
}

impl Shell {
    /// The turn list: a search box over the five columns the source searches, then
    /// twelve turns per page, oldest first.
    pub(crate) fn task_column(&self, theme: &Theme, weak: WeakEntity<Self>, needle: &str) -> Stateful<Div> {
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
            .child(self.task_list_title(theme, weak.clone(), tasks.len()))
            .child(div().w_full().child(Input::new(&self.task_search).cleanable(true)));

        if let Some(notice) = &self.task_notice {
            column = column.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(notice.clone()),
            );
        }

        if visible.is_empty() {
            column = column.child(empty_note(theme, tr(self.lang, "taskNoTasks")));
        }
        for task in visible {
            column = column.child(self.task_row(theme, weak.clone(), task));
        }
        if total_pages > 1 {
            column = column.child(pager(
                theme,
                weak.clone(),
                "task",
                page,
                total_pages,
                self.lang,
                apply_task_page,
            ));
        }
        if !visible.is_empty() {
            let page_ids: Vec<String> = visible
                .iter()
                .map(|task| task.task_id.clone())
                .collect();
            column = column.child(self.task_selection_footer(theme, weak, &page_ids));
        }
        column
    }

    /// 任务列表标题栏：标题 + 数量在左，刷新与批量删除两枚图标在右
    /// （源 `TaskToolbarActions.jsx`；没勾选时删除按钮禁用）。
    fn task_list_title(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        total: usize,
    ) -> AnyElement {
        let lang = self.lang;
        let refresh_target = weak.clone();
        let delete_target = weak;
        h_flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pb_1()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "taskListTitle")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(total.to_string()),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("task-refresh")
                            .ghost()
                            .compact()
                            .icon(gpui_kit::assets::IconName::RefreshCw)
                            .tooltip(tr(lang, "taskListRefresh"))
                            .on_click(move |_, _, cx| {
                                let target = refresh_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.refresh_tasks();
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        Button::new("task-batch-delete")
                            .ghost()
                            .compact()
                            .icon(gpui_kit::assets::IconName::Trash)
                            .tooltip(tr(lang, "taskListBatchDelete"))
                            .on_click(move |_, _, cx| {
                                let target = delete_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.open_task_batch_delete();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// 列表页尾的「选择」全选行与已选中计数（源 `session-task-head`，排在分页条后）。
    fn task_selection_footer(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        page_ids: &[String],
    ) -> AnyElement {
        let lang = self.lang;
        let all_selected = !page_ids.is_empty()
            && page_ids
                .iter()
                .all(|id| self.selected_task_ids.contains(id));
        let ids = page_ids.to_vec();
        let target = weak;
        let checkbox = checkbox_box(theme, all_selected);
        h_flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_1()
            .child(
                h_flex()
                    .id("task-select-all")
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .click(theme, move |_, _, cx| {
                        let target = target.clone();
                        let ids = ids.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.toggle_page_selection(&ids);
                            cx.notify();
                        });
                    })
                    .child(checkbox)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "taskListColumnSelect")),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{}: {}",
                        tr(lang, "taskListSelected"),
                        self.selected_task_ids.len()
                    )),
            )
            .into_any_element()
    }

    /// One turn. Its meta line carries the status badge, the created time, the
    /// model (or provider), the event count, and the 「更多操作」 menu at the
    /// lower right (`TaskRowActions.jsx`).
    pub(crate) fn task_row(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        task: &Task,
    ) -> Stateful<Div> {
        let id = task.task_id.clone();
        let selected = self.selected_task.as_deref() == Some(id.as_str());
        let checked = self.selected_task_ids.contains(&id);
        let model = match task.model_name.as_deref() {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => task.provider.clone(),
        };
        let title = if task.name.is_empty() {
            task.query.as_str()
        } else {
            task.name.as_str()
        };
        let agent_label = task_agent_label(self, task);
        let select_target = weak.clone();
        let toggle_target = weak.clone();
        let toggle_id = id.clone();
        let menu = self.task_row_menu(weak, task);

        row(theme, selected)
            .id(SharedString::from(format!("task-{id}")))
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .min_w(px(0.))
                    .child(
                        div()
                            .id(SharedString::from(format!("task-select-{id}")))
                            .flex_shrink_0()
                            .mt(px(2.))
                            .cursor_pointer()
                            .click(theme, move |_, _, cx| {
                                cx.stop_propagation();
                                let target = toggle_target.clone();
                                let task_id = toggle_id.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.toggle_task_selected(&task_id);
                                    cx.notify();
                                });
                            })
                            .child(checkbox_box(theme, checked)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .text_ellipsis()
                                    .pr_4()
                                    .child(shorten(title, 90)),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_wrap()
                                    .min_w(px(0.))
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
                                            .rounded_full()
                                            .px_1()
                                            .bg(theme.muted)
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(agent_label),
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
                                    .child(menu),
                            ),
                    ),
            )
            .click(theme, move |_, _, app| {
                let id = id.clone();
                let _ = select_target.update(app, |this, cx| {
                    this.select_task(id);
                    this.watch_selected_task(cx);
                    cx.notify();
                });
            })
    }

    /// The row's 「⋯」 menu, six entries in the source's order. Disabled in
    /// spirit rather than greyed: an entry the window cannot carry answers with
    /// the reason instead of silently doing nothing, because a greyed entry
    /// never says *why* (`gpui-component` 的菜单项没有禁用态可用).
    pub(crate) fn task_row_menu(&self, weak: WeakEntity<Shell>, task: &Task) -> AnyElement {
        use std::rc::Rc;

        let lang = self.lang;
        let task_id = task.task_id.clone();
        let frozen = in_flight(&task.status);

        // The menu builder runs again on every open, and the menu builder's
        // closure is an `Fn`: it cannot hand its captures out by value. So each
        // entry's payload travels in an `Rc`, cloned once per open and once per
        // click — the same shape `ui::select` uses for its options.
        let copy = Rc::new((weak.clone(), task.query.clone()));
        let edit = Rc::new((weak.clone(), task_id.clone(), frozen));
        let rerun = Rc::new((weak.clone(), task_id.clone(), frozen));
        let fork = Rc::new((weak.clone(), task_id.clone(), frozen));
        let revert = Rc::new((weak.clone(), frozen));
        let delete = Rc::new((weak, task_id.clone(), shorten(&task.query, 40)));

        Button::new(SharedString::from(format!("task-menu-{task_id}")))
            .ghost()
            .compact()
            .icon(gpui_kit::assets::IconName::Ellipsis)
            .tooltip(tr(lang, "taskMoreActions"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let copy = copy.clone();
                let edit = edit.clone();
                let rerun = rerun.clone();
                let fork = fork.clone();
                let revert = revert.clone();
                let delete = delete.clone();
                menu.min_w(px(220.))
                    .item(
                        PopupMenuItem::new(tr(lang, "taskCopyPrompt").to_string())
                            .on_click(move |_, _, cx| {
                                let (target, prompt) = copy.as_ref().clone();
                                cx.write_to_clipboard(ClipboardItem::new_string(prompt));
                                let _ = target.update(cx, |this, cx| {
                                    this.copy_task_prompt();
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr(lang, "taskEdit").to_string())
                            .on_click(move |_, window, cx| {
                                let (target, task_id, frozen) = edit.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    if frozen {
                                        this.frozen_task_refused();
                                    } else {
                                        this.edit_composer_task(task_id, window, cx);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr(lang, "taskRerun").to_string())
                            .on_click(move |_, window, cx| {
                                let (target, task_id, frozen) = rerun.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    if frozen {
                                        this.frozen_task_refused();
                                    } else {
                                        this.rerun_task(task_id, window, cx);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr(lang, "taskFork").to_string())
                            .on_click(move |_, _, cx| {
                                let (target, task_id, frozen) = fork.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    if frozen {
                                        this.frozen_task_refused();
                                    } else {
                                        this.fork_task(task_id);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr(lang, "taskRevert").to_string())
                            .on_click(move |_, _, cx| {
                                let (target, frozen) = revert.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    if frozen {
                                        this.frozen_task_refused();
                                    } else {
                                        this.revert_task_changes();
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(tr(lang, "taskDelete").to_string())
                            .on_click(move |_, _, cx| {
                                let (target, task_id, name) = delete.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.task_delete_pending = Some((task_id, name));
                                    cx.notify();
                                });
                            }),
                    )
            })
            .into_any_element()
    }
}

/// 任务行的复选框外观：勾上时蓝底白勾，未勾是一圈边。
fn checkbox_box(theme: &Theme, checked: bool) -> Div {
    let base = div()
        .size(px(14.))
        .rounded_sm()
        .border_1()
        .border_color(if checked { theme.primary } else { theme.border })
        .flex()
        .items_center()
        .justify_center();
    if checked {
        base.bg(theme.primary).child(
            Icon::new(gpui_kit::assets::IconName::Check)
                .size(px(10.))
                .text_color(theme.primary_foreground),
        )
    } else {
        base
    }
}

/// 任务行的智能体徽标文字：`resolveAgentName`（内置 build/ask/plan 走
/// `modeBuild/modeAsk/modePlan` 文案，自定义智能体用它的名字，认不出的 id 原样）。
fn task_agent_label(shell: &Shell, task: &Task) -> String {
    if let Some(agent) = shell
        .data
        .agents
        .iter()
        .find(|agent| agent.agent_id == task.agent_id)
    {
        if agent.is_builtin {
            if let Some(key) = match agent.agent_id.as_str() {
                "build" => Some("modeBuild"),
                "ask" => Some("modeAsk"),
                "plan" => Some("modePlan"),
                _ => None,
            } {
                return tr(shell.lang, key).to_string();
            }
        }
        if !agent.name.is_empty() {
            return agent.name.clone();
        }
    }
    match task.agent_id.as_str() {
        "build" => tr(shell.lang, "modeBuild").to_string(),
        "ask" => tr(shell.lang, "modeAsk").to_string(),
        "plan" => tr(shell.lang, "modePlan").to_string(),
        other => other.to_string(),
    }
}
