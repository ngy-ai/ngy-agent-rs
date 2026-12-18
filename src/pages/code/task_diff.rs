//! 任务检查点在编辑区里的两种只读视图（ADR-222）：
//!
//! - 点击变更文件：存在的文件走 `open_code_file` 打开磁盘内容；被任务删除的
//!   文件改用检查点快照打开只读文本页签，不写回磁盘。
//! - 点击 diff 图标：把 `checkpoints::task_change_diff` 的 git diff 交给
//!   gpui-kit 的 `Diff` 组件，在编辑区里显示带语法高亮与行号的只读 diff。

use gpui_kit::component::diff::{Diff, DiffFile, DiffState};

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
        let (state, notice) = match DiffFile::parse(&payload.diff) {
            Ok(files) if !files.is_empty() => {
                let state = cx.new(|cx| DiffState::new(files, cx));
                (state, None)
            }
            Ok(_) => {
                let state = cx.new(|cx| DiffState::new(Vec::new(), cx));
                (state, Some(tr(self.lang, "revertPreviewEmpty").to_string()))
            }
            Err(error) => {
                let state = cx.new(|cx| DiffState::new(Vec::new(), cx));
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
            div()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .child(Diff::new(state)),
        )
        .into_any_element()
    }
}
