//! 任务检查点：查看变更、在编辑区打开文件 / diff、撤销，以及编辑 / 重跑前的会话截断。
//!
//! 变更列表直接展开在结果区的元信息行下面，不再盖住整窗：点文件在编辑区打开
//! 内容，点行尾的 diff 图标在编辑区打开只读 diff 页签；列表保持可见，可以连续
//! 查看多个文件。撤销只改任务自己的分支，冲突文件留给用户，不覆盖别人的改动
//! （ADR-222）。

use std::sync::atomic::Ordering;

use agent_rs::checkpoints::{self, TruncateOutcome};
use checkpoint_rs::Change;
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;

use super::runtime::task_running_status;
use crate::*;

/// 一次撤销在列表里回显的结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TaskRevertView {
    pub(crate) restored: Vec<String>,
    pub(crate) conflicts: Vec<String>,
    pub(crate) skipped: Vec<String>,
}

/// 展开在结果区里的变更列表状态。
pub(crate) struct TaskChangesState {
    pub(crate) task_id: String,
    pub(crate) available: bool,
    pub(crate) reason: String,
    pub(crate) files: Vec<Change>,
    pub(crate) error: Option<String>,
    pub(crate) result: Option<TaskRevertView>,
}

impl TaskChangesState {
    fn empty(task_id: String) -> Self {
        Self {
            task_id,
            available: false,
            reason: String::new(),
            files: Vec::new(),
            error: None,
            result: None,
        }
    }
}

/// 没有冲突的文件路径；源里「撤销全部」只把这些交给后端。
pub(crate) fn undoable_paths(files: &[Change]) -> Vec<String> {
    files
        .iter()
        .filter(|file| !file.conflict)
        .map(|file| file.path.clone())
        .collect()
}

/// 源 `taskEditFlow.js` 在撤销冲突时的错误句。
pub(crate) fn revert_blocked_message(lang: Lang, blocked: &[String]) -> String {
    if blocked.is_empty() {
        tr(lang, "revertFailed").to_string()
    } else {
        format!(
            "{} {} {}",
            tr(lang, "revertFailed"),
            tr(lang, "revertConflictNote"),
            blocked.join(", ")
        )
    }
}

/// 「查看变更」按钮的文案：读到可用的变更数量时写成 `查看变更 (3)`，检查点
/// 不可用或尚未读取时只保留动作名，不伪造数字。
pub(crate) fn task_changes_button_label(lang: Lang, count: Option<usize>) -> String {
    let label = tr(lang, "taskChangesView");
    match count {
        Some(count) => format!("{label} ({count})"),
        None => label.to_string(),
    }
}

fn change_status_label(lang: Lang, status: &str) -> String {
    let key = match status {
        "added" => "changeStatusAdded",
        "deleted" => "changeStatusDeleted",
        _ => "changeStatusModified",
    };
    tr(lang, key).to_string()
}

impl Shell {
    /// 展开某个任务的变更列表；从任务行菜单进入时先选中这条任务，让列表落在
    /// 它自己的结果区下面。
    pub(crate) fn open_task_changes(&mut self, task_id: String) {
        if self.selected_task.as_deref() != Some(task_id.as_str()) {
            self.select_task(task_id.clone());
        }
        let mut state = TaskChangesState::empty(task_id.clone());
        match &self.store {
            Some(store) => match checkpoints::task_changes(store, &task_id) {
                Ok(payload) => {
                    state.available = payload.available;
                    state.reason = payload.reason;
                    state.files = payload.files;
                }
                Err(error) => state.error = Some(error),
            },
            None => state.error = Some("Storage unavailable.".to_string()),
        }
        if self.selected_task.as_deref() == Some(task_id.as_str()) {
            let running = self
                .data
                .tasks
                .iter()
                .find(|task| task.task_id == task_id)
                .is_some_and(|task| task_running_status(&task.status));
            self.task_pane.changes_count =
                (state.available && state.error.is_none()).then_some(state.files.len());
            self.task_pane.changes_checked = !running;
        }
        self.task_changes = Some(state);
    }

    /// 结果区的「查看变更」：未展开就读取并展开，已展开再点一次收起。
    pub(crate) fn toggle_selected_task_changes(&mut self) {
        let Some(task_id) = self.selected_task.clone() else {
            return;
        };
        if self
            .task_changes
            .as_ref()
            .is_some_and(|state| state.task_id == task_id)
        {
            self.close_task_changes();
        } else {
            self.open_task_changes(task_id);
        }
    }

    pub(crate) fn close_task_changes(&mut self) {
        self.task_changes = None;
    }

    /// 撤销选中的文件（或「撤销全部」传来的无冲突子集）。
    pub(crate) fn undo_task_changes(&mut self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let Some(task_id) = self
            .task_changes
            .as_ref()
            .map(|state| state.task_id.clone())
        else {
            return;
        };
        let Some(store) = &self.store else {
            return;
        };
        match checkpoints::revert_task(store, &task_id, Some(&paths), false) {
            Ok(result) => {
                if let Some(state) = self.task_changes.as_mut() {
                    state.result = Some(TaskRevertView {
                        restored: result.result.restored.clone(),
                        conflicts: result.result.conflicts.clone(),
                        skipped: result.result.skipped.clone(),
                    });
                    state.error = None;
                    match checkpoints::task_changes(store, &task_id) {
                        Ok(payload) => {
                            state.available = payload.available;
                            state.reason = payload.reason;
                            state.files = payload.files;
                        }
                        Err(error) => state.error = Some(error),
                    }
                }
                if self.selected_task.as_deref() == Some(task_id.as_str()) {
                    let count = self.task_changes.as_ref().and_then(|state| {
                        (state.available && state.error.is_none()).then_some(state.files.len())
                    });
                    self.task_pane.changes_count = count;
                    self.task_pane.changes_checked = true;
                }
                let _ = self.reload_console();
                if self.selected_task.as_deref() == Some(task_id.as_str()) {
                    self.refresh_selected_events();
                }
            }
            Err(error) => {
                if let Some(state) = self.task_changes.as_mut() {
                    state.error = Some(error);
                }
            }
        }
    }

    pub(crate) fn undo_all_task_changes(&mut self) {
        let paths = self
            .task_changes
            .as_ref()
            .map(|state| undoable_paths(&state.files))
            .unwrap_or_default();
        self.undo_task_changes(paths);
    }

    /// 编辑 / 重跑前的会话截断：撤销并删除这一轮及其后的同会话轮次，清掉
    /// 被删任务的运行时状态。冲突时保留任务并返回 blocked，由调用方显示。
    pub(crate) fn truncate_for_replacement(
        &mut self,
        task_id: &str,
        session_id: Option<&str>,
    ) -> Result<TruncateOutcome, String> {
        let outcome = {
            let Some(store) = &self.store else {
                return Err("Storage unavailable.".to_string());
            };
            checkpoints::truncate_session_from_task(store, task_id, session_id)?
        };
        if outcome.deleted {
            self.selected_task_ids
                .retain(|id| !outcome.removed.contains(id));
            if let Some(active) = &self.task_runtime.active
                && outcome.removed.contains(&active.task_id)
            {
                active.cancel.store(true, Ordering::SeqCst);
                self.task_runtime.active = None;
                self.clear_task_prompt();
            }
            if self
                .selected_task
                .as_ref()
                .is_some_and(|id| outcome.removed.contains(id))
            {
                clear_task_selection(self);
            }
        }
        let _ = self.reload_console();
        Ok(outcome)
    }

    /// 重新执行：先撤销并删除这一轮及之后的轮次，再用原提示词发起新任务。
    pub(crate) fn rerun_task(
        &mut self,
        task_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self
            .data
            .tasks
            .iter()
            .find(|task| task.task_id == task_id)
            .cloned()
        else {
            self.task_notice = Some("Task not found.".to_string());
            return;
        };
        let session_id = task
            .session_id
            .clone()
            .or_else(|| self.selected_session.clone());
        let outcome = match self.truncate_for_replacement(&task_id, session_id.as_deref()) {
            Ok(outcome) => outcome,
            Err(error) => {
                self.task_notice = Some(error);
                return;
            }
        };
        if !outcome.deleted {
            self.task_notice = Some(revert_blocked_message(self.lang, &outcome.blocked));
            return;
        }
        let model_id = task
            .model_id
            .filter(|id| self.data.models.iter().any(|model| model.model_id == *id));
        let agent_id = if task.agent_id.trim().is_empty() {
            "build".to_string()
        } else {
            task.agent_id.clone()
        };
        let request = agent_rs::launch::LaunchRequest {
            query: task.query,
            images: Vec::new(),
            session_id: session_id.or_else(|| self.selected_session.clone()),
            model_id,
            agent_id: Some(agent_id),
            permission_mode: None,
        };
        if let Err(error) = self.launch_task_request(request, window, cx, false) {
            self.task_notice = Some(error);
        }
    }

    /// 结果区里的变更列表：文件数、逐文件增删行数、打开内容 / diff、撤销。
    pub(crate) fn task_changes_panel(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let Some(state) = self.task_changes.as_ref() else {
            return div().into_any_element();
        };
        if self.selected_task.as_deref() != Some(state.task_id.as_str()) {
            return div().into_any_element();
        }

        let mut panel = v_flex()
            .id("task-changes-panel")
            .w_full()
            .min_w(px(0.))
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted.opacity(0.25));

        if let Some(error) = &state.error {
            panel = panel.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        if !state.available {
            let reason = if state.reason.is_empty() {
                tr(lang, "revertUnavailable").to_string()
            } else {
                state.reason.clone()
            };
            panel = panel.child(div().text_sm().text_color(theme.red).child(reason));
        } else if state.files.is_empty() {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "revertEmpty")),
            );
        } else {
            let undoable = undoable_paths(&state.files);
            let all_target = weak.clone();
            let all_button = Button::new("task-changes-undo-all")
                .outline()
                .compact()
                .label(tr(lang, "taskChangesUndoAll"))
                .disabled(undoable.is_empty())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let target = all_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.undo_all_task_changes();
                        cx.notify();
                    });
                });
            panel = panel.child(
                h_flex()
                    .w_full()
                    .min_w(px(0.))
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} {}",
                                state.files.len(),
                                tr(lang, "taskChangesFiles")
                            )),
                    )
                    .child(all_button),
            );

            let mut list = v_flex()
                .id("task-changes-list")
                .w_full()
                .min_w(px(0.))
                .gap(px(2.))
                .max_h(px(320.))
                .overflow_y_scroll();
            for file in &state.files {
                list = list.child(self.task_change_row(theme, weak.clone(), &state.task_id, file));
            }
            panel = panel.child(list);
        }

        if let Some(result) = &state.result {
            if !result.restored.is_empty() {
                panel = panel.child(div().text_xs().text_color(theme.muted_foreground).child(
                    format!("{} {}", tr(lang, "revertDone"), result.restored.join(", ")),
                ));
            }
            if !result.conflicts.is_empty() {
                panel = panel.child(div().text_xs().text_color(theme.red).child(format!(
                    "{} {}",
                    tr(lang, "revertConflictNote"),
                    result.conflicts.join(", ")
                )));
            }
            if !result.skipped.is_empty() {
                panel = panel.child(div().text_xs().text_color(theme.red).child(format!(
                    "{} {}",
                    tr(lang, "revertConflictNote"),
                    result.skipped.join(", ")
                )));
            }
        }

        panel.into_any_element()
    }

    fn task_change_row(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        task_id: &str,
        file: &Change,
    ) -> AnyElement {
        let lang = self.lang;
        let path = file.path.clone();
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        let icon = crate::assets::material_icons::icon_path(
            crate::assets::material_icons::file_icon_id(&name),
        );
        let status_color = match file.status.as_str() {
            "added" => theme.foreground,
            "deleted" => theme.red,
            _ => theme.muted_foreground,
        };

        let main_target = weak.clone();
        let main_task = task_id.to_string();
        let main_path = path.clone();
        let mut info = v_flex()
            .flex_1()
            .min_w(px(0.))
            .gap(px(1.))
            .child(
                h_flex()
                    .w_full()
                    .min_w(px(0.))
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(status_color)
                            .child(change_status_label(lang, &file.status)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_sm()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .child(path.clone()),
            );
        if file.conflict {
            info = info.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(tr(lang, "taskChangesConflict")),
            );
        }

        let main = h_flex()
            .id(SharedString::from(format!("task-change-file-{path}")))
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .gap_2()
            .rounded_md()
            .px_1()
            .py_1()
            .click(theme, move |_, window, cx| {
                let target = main_target.clone();
                let task_id = main_task.clone();
                let path = main_path.clone();
                let _ = target.update(cx, |this, cx| {
                    match this.open_task_change_file(&task_id, &path, window, cx) {
                        Ok(()) => {
                            if let Some(state) = this.task_changes.as_mut() {
                                state.error = None;
                            }
                        }
                        Err(error) => {
                            if let Some(state) = this.task_changes.as_mut() {
                                state.error = Some(error);
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .child(
                gpui_kit::img(icon)
                    .size(px(16.))
                    .flex_shrink_0()
                    .into_any_element(),
            )
            .child(info);

        let diff_target = weak.clone();
        let diff_task = task_id.to_string();
        let diff_path = path.clone();
        let diff_button = Button::new(SharedString::from(format!("task-change-diff-{path}")))
            .ghost()
            .compact()
            .icon(IconName::FileDiff)
            .tooltip(tr(lang, "taskChangesDiff"))
            .accessibility_label(tr(lang, "taskChangesDiff").to_string())
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let target = diff_target.clone();
                let task_id = diff_task.clone();
                let path = diff_path.clone();
                let _ = target.update(cx, |this, cx| {
                    match this.open_task_change_diff(&task_id, &path, window, cx) {
                        Ok(()) => {
                            if let Some(state) = this.task_changes.as_mut() {
                                state.error = None;
                            }
                        }
                        Err(error) => {
                            if let Some(state) = this.task_changes.as_mut() {
                                state.error = Some(error);
                            }
                        }
                    }
                    cx.notify();
                });
            });

        let undo_target = weak;
        let undo_path = path.clone();
        let undo_button = Button::new(SharedString::from(format!("task-change-undo-{path}")))
            .outline()
            .compact()
            .label(tr(lang, "taskChangesUndo"))
            .tooltip(if file.conflict {
                tr(lang, "taskChangesConflict")
            } else {
                tr(lang, "taskChangesUndo")
            })
            .disabled(file.conflict)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let target = undo_target.clone();
                let path = undo_path.clone();
                let _ = target.update(cx, |this, cx| {
                    this.undo_task_changes(vec![path.clone()]);
                    cx.notify();
                });
            });

        h_flex()
            .w_full()
            .min_w(px(0.))
            .items_center()
            .gap_2()
            .child(main)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .whitespace_nowrap()
                            .text_color(theme.foreground)
                            .child(format!("+{}", file.additions)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .whitespace_nowrap()
                            .text_color(theme.red)
                            .child(format!("-{}", file.deletions)),
                    )
                    .child(diff_button)
                    .child(undo_button),
            )
            .into_any_element()
    }
}
