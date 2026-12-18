//! 任务检查点在编辑区里的两种只读视图（ADR-222 / ADR-226）：
//!
//! - 点击变更文件：存在的文件走 `open_code_file` 打开磁盘内容；被任务删除的
//!   文件改用检查点快照打开只读文本页签，不写回磁盘。
//! - 点击 diff 图标：把 `checkpoints::task_change_diff` 的 git diff 交给
//!   gpui-kit 的 `Diff` 组件，在编辑区里显示带语法高亮与行号的只读 diff。
//!   文本文件用检查点的完整前后文本生成全文件 diff，默认左右并排（左原始、
//!   右改后），首帧后滚到第一处变更；二进制 / 过大文件退回 git 补丁。

use gpui_kit::component::diff::{
    Diff, DiffFile, DiffHunkSeparator, DiffLinePosition, DiffMode, DiffSide, DiffState,
};
use similar::{ChangeTag, TextDiff};

use crate::*;

/// diff 页签在编辑区里的唯一键；和真实路径分开，同一文件可以同时开内容与
/// diff 两个页签。
pub(crate) fn task_diff_tab_key(task_id: &str, path: &str) -> String {
    format!("diff:{task_id}:{path}")
}

/// 已删除文件的只读快照页签键。
pub(crate) fn task_snapshot_tab_key(task_id: &str, path: &str) -> String {
    format!("snapshot:{task_id}:{path}")
}

/// 差异页签有可比较的文本行时才显示「单栏 / 并排」切换；二进制或纯元数据
/// 变更没有可切换的两列。
pub(crate) fn task_diff_has_text_changes(state: &DiffState) -> bool {
    state
        .files()
        .iter()
        .any(|file| file.additions() > 0 || file.deletions() > 0)
}

fn quoted_diff_path(path: &str) -> String {
    format!(
        "\"{}\"",
        path.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t")
    )
}

/// 用检查点里的完整前后文本写一条覆盖全文件的统一 diff。
///
/// `similar` 自带的 unified writer 不保留 CRLF，所以这里直接按行写 hunk；
/// 上下两列都能看到原文与改后文，而不是只有 git 默认的 3 行上下文。返回补丁
/// 和第一处变更的位置（原始侧不存在时取改后侧），供打开页签后滚到变更处。
pub(crate) fn full_file_task_diff(
    path: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> Option<(String, Option<DiffLinePosition>)> {
    let (Some(before), Some(after)) = (before, after) else {
        return None;
    };
    if before == after {
        return None;
    }
    let old_lines: Vec<&str> = before.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = after.split_inclusive('\n').collect();
    if old_lines.is_empty() && new_lines.is_empty() {
        return None;
    }
    let old_name = if old_lines.is_empty() {
        "/dev/null".to_string()
    } else {
        quoted_diff_path(path)
    };
    let new_name = if new_lines.is_empty() {
        "/dev/null".to_string()
    } else {
        quoted_diff_path(path)
    };
    let diff = TextDiff::from_slices(&old_lines, &new_lines);
    let mut patch = format!(
        "--- {old_name}\n+++ {new_name}\n@@ -{},{} +{},{} @@\n",
        usize::from(!old_lines.is_empty()),
        old_lines.len(),
        usize::from(!new_lines.is_empty()),
        new_lines.len()
    );
    let mut first_change = None;
    for op in diff.ops() {
        for change in diff.iter_changes(op) {
            let tag = change.tag();
            if tag != ChangeTag::Equal && first_change.is_none() {
                first_change = if let Some(ix) = change.new_index() {
                    Some(DiffLinePosition::new(path, DiffSide::Modified, ix + 1))
                } else {
                    change
                        .old_index()
                        .map(|ix| DiffLinePosition::new(path, DiffSide::Original, ix + 1))
                };
            }
            patch.push(match tag {
                ChangeTag::Equal => ' ',
                ChangeTag::Delete => '-',
                ChangeTag::Insert => '+',
            });
            patch.push_str(change.value());
            if !change.value().ends_with('\n') {
                patch.push_str("\n\\ No newline at end of file\n");
            }
        }
    }
    Some((patch, first_change))
}

impl Shell {
    /// 让编辑区上下文切到任务所属工作区；停靠态下若右侧面板被收起，先展开
    /// 资源管理面板，文件列才有位置出现（与点击输入框文件 chip 同一路径）。
    fn ensure_task_change_editor(
        &mut self,
        task_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let workspace_id = self
            .data
            .tasks
            .iter()
            .find(|task| task.task_id == task_id)
            .and_then(|task| task.session_id.as_deref())
            .and_then(|session_id| {
                self.data
                    .sessions
                    .iter()
                    .find(|session| session.session_id == session_id)
            })
            .and_then(|session| session.workspace_id.clone())
            .ok_or_else(|| tr(self.lang, "workspaceListEmpty").to_string())?;

        if !self.code.open && self.workbench.right_panel.is_none() {
            self.workbench.right_panel = Some(WorkbenchPanel::Explorer);
        }
        if self.code.root.is_some() && self.code.workspace_id == workspace_id {
            self.workbench.dock_note = None;
            return Ok(());
        }
        match self.retarget_docked_code_workspace(&workspace_id, window, cx) {
            Ok(()) => {
                self.workbench.dock_note = None;
                Ok(())
            }
            Err(error) => {
                if !self.code.open {
                    self.workbench.dock_note = Some(error.clone());
                }
                Err(error)
            }
        }
    }

    /// 变更列表点击文件：在编辑区显示文件内容。
    pub(crate) fn open_task_change_file(
        &mut self,
        task_id: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.ensure_task_change_editor(task_id, window, cx)?;
        self.show_workbench_file_pane();
        let exists = self
            .code_media_abs_path(path)
            .is_some_and(|absolute| absolute.is_file());
        if exists {
            self.open_code_file(path, window, cx);
            return Ok(());
        }
        // 文件已被任务删除：用检查点里的文本快照打开只读页签。
        let Some(store) = &self.store else {
            return Err("Storage unavailable.".to_string());
        };
        let payload = agent_rs::checkpoints::task_change_diff(store, task_id, path)?;
        let content = payload
            .after
            .filter(|text| !text.is_empty())
            .or(payload.before);
        let Some(content) = content else {
            return Err(tr(self.lang, "revertPreviewEmpty").to_string());
        };
        self.open_task_change_snapshot(task_id, path, content, window, cx);
        Ok(())
    }

    fn open_task_change_snapshot(
        &mut self,
        task_id: &str,
        path: &str,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = task_snapshot_tab_key(task_id, path);
        if let Some(existing) = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.key == key)
            .map(|tab| tab.key.clone())
        {
            self.code.active_tab = Some(existing);
            self.code.file_error = None;
            self.code.notice = None;
            self.reveal_active_code_tab();
            self.sync_code_media_for_active_tab(cx);
            return;
        }
        let size = content.len() as u64;
        let profile = code_editor_profile(path, size);
        let editor_content = content.clone();
        let editor = cx.new(|cx| {
            let state = EditorState::new(window, cx)
                .folding(profile.folding)
                .soft_wrap(profile.soft_wrap)
                .default_value(editor_content);
            if profile.language != "plaintext" {
                state.language(profile.language)
            } else {
                state
            }
        });
        let editor_subscription = cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.code.tabs.push(CodeTab {
            key: key.clone(),
            path: path.to_string(),
            saved: content,
            content: CodeTabContent::Text { editor },
            size,
            pinned: false,
            open_mode: CodeOpenMode::Text,
            editor_subscription: Some(editor_subscription),
            read_only: true,
            checkpoint_view: true,
        });
        self.code.active_tab = Some(key);
        self.code.file_error = None;
        self.code.notice = None;
        self.reveal_active_code_tab();
        self.sync_code_media_for_active_tab(cx);
    }

    /// 变更列表的 diff 图标：在编辑区显示只读 diff 编辑器。
    pub(crate) fn open_task_change_diff(
        &mut self,
        task_id: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.ensure_task_change_editor(task_id, window, cx)?;
        self.show_workbench_file_pane();
        let key = task_diff_tab_key(task_id, path);
        if let Some(existing) = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.key == key)
            .map(|tab| tab.key.clone())
        {
            self.code.active_tab = Some(existing);
            self.code.file_error = None;
            self.code.notice = None;
            self.reveal_active_code_tab();
            self.sync_code_media_for_active_tab(cx);
            return Ok(());
        }
        let Some(store) = &self.store else {
            return Err("Storage unavailable.".to_string());
        };
        let payload = agent_rs::checkpoints::task_change_diff(store, task_id, path)?;
        let mut first_change = None;
        let parsed =
            match full_file_task_diff(path, payload.before.as_deref(), payload.after.as_deref()) {
                Some((patch, position)) => match DiffFile::parse(&patch) {
                    Ok(files) if !files.is_empty() => {
                        first_change = position;
                        Ok(files)
                    }
                    _ => DiffFile::parse(&payload.diff),
                },
                None => DiffFile::parse(&payload.diff),
            };
        let (state, notice) = match parsed {
            Ok(files) if !files.is_empty() => {
                let state = cx.new(|cx| {
                    DiffState::new(files, cx)
                        .with_mode(DiffMode::Split)
                        .with_context_lines(None)
                });
                (state, None)
            }
            Ok(_) => {
                let state = cx.new(|cx| {
                    DiffState::new(Vec::new(), cx)
                        .with_mode(DiffMode::Split)
                        .with_context_lines(None)
                });
                (state, Some(tr(self.lang, "revertPreviewEmpty").to_string()))
            }
            Err(error) => {
                let state = cx.new(|cx| {
                    DiffState::new(Vec::new(), cx)
                        .with_mode(DiffMode::Split)
                        .with_context_lines(None)
                });
                (
                    state,
                    Some(trf(
                        self.lang,
                        "taskChangesDiffFailed",
                        &[&error.to_string()],
                    )),
                )
            }
        };
        let scroll_state = state.clone();
        self.code.tabs.push(CodeTab {
            key: key.clone(),
            path: path.to_string(),
            saved: String::new(),
            content: CodeTabContent::Diff { state, notice },
            size: 0,
            pinned: false,
            open_mode: CodeOpenMode::Text,
            editor_subscription: None,
            read_only: true,
            checkpoint_view: true,
        });
        self.code.active_tab = Some(key);
        self.code.file_error = None;
        self.code.notice = None;
        self.reveal_active_code_tab();
        self.sync_code_media_for_active_tab(cx);
        if let Some(position) = first_change {
            // 全文件 diff 的第一处变更可能远在文件下方；等首帧布局量完粘性
            // 文件头后再滚，`scroll_to_line` 会把目标行让到文件头下面（与源
            // Monaco 的「打开即滚到第一处变更」一致，ADR-226）。
            let line = position.line().saturating_sub(1).max(1);
            let target = DiffLinePosition::new(path, position.side(), line);
            cx.on_next_frame(window, move |_, _, cx| {
                scroll_state.update(cx, |state, cx| {
                    state.scroll_to_line(target.clone(), cx);
                });
            });
        }
        Ok(())
    }

    /// 编辑区里的 diff 正文；没有可显示的文件时只画一行说明。
    pub(crate) fn code_task_diff_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        state: &Entity<DiffState>,
        notice: Option<&str>,
    ) -> AnyElement {
        let lang = self.lang;
        if state.read(cx).files().is_empty() {
            let message = notice
                .map(str::to_string)
                .unwrap_or_else(|| tr(lang, "revertPreviewEmpty").to_string());
            return v_flex()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .items_center()
                .justify_center()
                .p_4()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(message),
                )
                .into_any_element();
        }
        let mut body = v_flex().flex_1().min_h(px(0.)).min_w(px(0.)).w_full();
        if let Some(notice) = notice {
            body = body.child(
                div()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(notice.to_string()),
            );
        }
        body.child(
            div().flex_1().min_h(px(0.)).min_w(px(0.)).w_full().child(
                Diff::new(state)
                    .hunk_separator(DiffHunkSeparator::LineInfo)
                    .horizontal_scrollbar_mode(ScrollbarMode::Always),
            ),
        )
        .into_any_element()
    }
}
