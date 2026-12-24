//! 页签关闭、批量关闭、焦点归还与固定（从 `editor.rs` 拆出，守住单文件行数
//! 上限）。文件打开 / 保存状态与编辑区绘制仍住在 `editor.rs`。

use super::CodeClosePrompt;
use crate::*;
use gpui_kit::Focusable as _;

impl Shell {
    pub(crate) fn close_code_tab_path(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.code.tabs.iter().any(|tab| tab.key == key) {
            return;
        }
        self.close_code_tabs_now(&[key.to_string()], cx);
        self.code.file_error = None;
        eprintln!("[code] close tab {key}");
    }

    /// 用户关闭页签（关闭按钮 / Ctrl+W / 页签菜单 / 批量关闭）的统一入口：
    /// 目标里有未保存的文本页签时先弹 `codeDiscardChanges` 确认层，否则直接关。
    pub(crate) fn request_close_code_tabs(
        &mut self,
        keys: Vec<String>,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let targets: Vec<String> = self
            .code
            .tabs
            .iter()
            .filter(|tab| keys.iter().any(|key| key == &tab.key))
            .map(|tab| tab.key.clone())
            .collect();
        if targets.is_empty() {
            return;
        }
        if targets
            .iter()
            .any(|key| self.code_tab_dirty_by_key(key, cx))
        {
            self.code.pending_close = Some(CodeClosePrompt {
                keys: targets,
                focus,
            });
            cx.notify();
            return;
        }
        self.close_code_tabs_now(&targets, cx);
        if focus {
            self.focus_active_code_editor(window, cx);
        }
        cx.notify();
    }

    fn code_tab_dirty_by_key(&self, key: &str, cx: &Context<Self>) -> bool {
        self.code
            .tabs
            .iter()
            .find(|tab| tab.key == key)
            .is_some_and(|tab| match &tab.content {
                CodeTabContent::Text { editor } => {
                    !tab.read_only && code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved)
                }
                _ => false,
            })
    }

    /// 关闭确认层点「确认」：一次关掉待决页签，需要时把焦点交回编辑区。
    pub(crate) fn confirm_code_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.code.pending_close.take() else {
            return;
        };
        self.close_code_tabs_now(&prompt.keys, cx);
        if prompt.focus {
            self.focus_active_code_editor(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn cancel_code_close(&mut self, cx: &mut Context<Self>) {
        self.code.pending_close = None;
        cx.notify();
    }

    /// 真正移除页签并清理实时预览缓冲区 / 网页子窗口；单项关闭回落到前一个
    /// 页签（ADR-137），批量关闭回落到剩余最后一个（对齐源 `closePaths`）。
    fn close_code_tabs_now(&mut self, keys: &[String], cx: &mut Context<Self>) {
        if keys.is_empty() {
            return;
        }
        let active_removed = self
            .code
            .active_tab
            .as_deref()
            .is_some_and(|active| keys.iter().any(|key| key == active));
        let single_index = if keys.len() == 1 {
            self.code.tabs.iter().position(|tab| tab.key == keys[0])
        } else {
            None
        };
        let mut removed_buffers = Vec::new();
        for tab in &self.code.tabs {
            if !keys.iter().any(|key| key == &tab.key) {
                continue;
            }
            if matches!(tab.content, CodeTabContent::Text { .. }) && !code_tab_is_untitled(tab) {
                removed_buffers.push(tab.path.clone());
            }
            if let CodeTabContent::Web(web) = &tab.content
                && let Some(view) = &web.view
            {
                view.hide();
            }
        }
        for path in removed_buffers {
            self.code.live_preview_shared.remove_buffer(&path);
        }
        self.code
            .tabs
            .retain(|tab| !keys.iter().any(|key| key == &tab.key));
        if active_removed {
            self.code.active_tab = if let Some(index) = single_index {
                self.code
                    .tabs
                    .get(index.saturating_sub(1))
                    .or_else(|| self.code.tabs.first())
                    .map(|tab| tab.key.clone())
            } else {
                self.code.tabs.last().map(|tab| tab.key.clone())
            };
        }
        self.code.file_error = None;
        self.reveal_active_code_tab();
        self.sync_code_media_for_active_tab(cx);
        self.stop_code_live_preview_if_unused();
        eprintln!(
            "[code] closed {} tab(s), remaining={}",
            keys.len(),
            self.code.tabs.len()
        );
    }

    pub(crate) fn close_active_code_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.code.active_tab.clone() else {
            return;
        };
        self.request_close_code_tabs(vec![path], true, window, cx);
    }

    /// 关闭当前页签后把焦点交回文件编辑器：文本页签直接聚焦正文编辑器，
    /// 其余打开方式（预览 / 图片 / 二进制 / 归档 / diff）聚焦编辑区容器，
    /// 这样焦点仍留在文件编辑器里，连续按 Ctrl+W 仍能关闭下一个页签。
    pub(crate) fn focus_active_code_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab_ref() {
            if super::model::code_open_mode_uses_text_editor(tab.open_mode)
                && let CodeTabContent::Text { editor } = &tab.content
            {
                let focus = editor.focus_handle(cx);
                window.focus(&focus, cx);
                return;
            }
            if let Some(focus) = self.code.file_editor_focus.as_ref() {
                window.focus(focus, cx);
            }
            return;
        }
        // 整页编程模式没有页签也保留空编辑区；停靠态关掉最后一个页签后文件列
        // 会被隐藏，不能把焦点交给已经消失的容器。
        if self.code.open
            && let Some(focus) = self.code.file_editor_focus.as_ref()
        {
            window.focus(focus, cx);
        }
    }

    /// 右键菜单的「固定 / 取消固定」（ADR-136）：翻转后按固定优先稳定重排，
    /// 固定页签落在页签条左侧，原来的相对顺序不变。
    pub(crate) fn toggle_code_tab_pin(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.code.tabs.iter_mut().find(|tab| tab.key == key) else {
            return;
        };
        tab.pinned = !tab.pinned;
        let pinned = tab.pinned;
        self.code.tabs.sort_by_key(|tab| !tab.pinned);
        self.reveal_active_code_tab();
        eprintln!("[code] pin tab {key} -> {pinned}");
        cx.notify();
    }

    /// 批量关闭：关闭其它 / 左侧 / 右侧 / 全部（固定页签不在此列，由
    /// `code_tab_close_targets` 决定）。当前页签被关掉时退回剩余最后一个，与源
    /// `useCodeFiles.js::closePaths` 的落点一致。
    pub(crate) fn close_code_tabs_with(
        &mut self,
        key: &str,
        scope: CodeTabCloseScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs: Vec<(String, bool)> = self
            .code
            .tabs
            .iter()
            .map(|tab| (tab.key.clone(), tab.pinned))
            .collect();
        let Some(index) = tabs.iter().position(|(known, _)| known == key) else {
            return;
        };
        let targets = code_tab_close_targets(&tabs, index, scope);
        self.request_close_code_tabs(targets, false, window, cx);
    }
}
