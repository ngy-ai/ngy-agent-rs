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
            .child(pane_title(theme, tr(self.lang, "taskListTitle"), tasks.len()))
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
        let model = match task.model_name.as_deref() {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => task.provider.clone(),
        };
        let select_target = weak.clone();
        let menu = self.task_row_menu(weak, task);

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
                    ),
            )
            // 菜单按钮贴在行的右下角，与源一致：meta 行之后单独一行，右对齐。
            .child(
                h_flex()
                    .justify_end()
                    .w_full()
                    .min_w(px(0.))
                    .child(menu),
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
