//! 页签关闭、批量关闭、焦点归还与固定（从 `editor.rs` 拆出，守住单文件行数
//! 上限）。文件打开 / 保存状态与编辑区绘制仍住在 `editor.rs`。

use crate::*;

impl Shell {
    pub(crate) fn close_code_tab_path(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(index) = self.code.tabs.iter().position(|tab| tab.key == key) else {
            return;
        };
        let removed = self.code.tabs.remove(index);
        if matches!(removed.content, CodeTabContent::Text { .. }) && !code_tab_is_untitled(&removed)
        {
            self.code.live_preview_shared.remove_buffer(&removed.path);
        }
        if let CodeTabContent::Web(web) = &removed.content
            && let Some(view) = &web.view
        {
            view.hide();
        }
        if self.code.active_tab.as_deref() == Some(key) {
            let next = self
                .code
                .tabs
                .get(index.saturating_sub(1))
                .or_else(|| self.code.tabs.first())
                .map(|tab| tab.key.clone());
            self.code.active_tab = next;
        }
        self.code.file_error = None;
        self.reveal_active_code_tab();
        self.sync_code_media_for_active_tab(cx);
        self.stop_code_live_preview_if_unused();
        eprintln!("[code] close tab {key}");
    }

    pub(crate) fn close_active_code_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.code.active_tab.clone() else {
            return;
        };
        self.close_code_tab_path(&path, cx);
        self.focus_active_code_editor(window, cx);
        cx.notify();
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
        if targets.is_empty() {
            return;
        }
        let active_closed = self
            .code
            .active_tab
            .as_deref()
            .is_some_and(|active| targets.iter().any(|target| target.as_str() == active));
        let closed_buffers: Vec<String> = self
            .code
            .tabs
            .iter()
            .filter(|tab| {
                targets.iter().any(|target| target == &tab.key)
                    && matches!(tab.content, CodeTabContent::Text { .. })
                    && !code_tab_is_untitled(tab)
            })
            .map(|tab| tab.path.clone())
            .collect();
        for path in closed_buffers {
            self.code.live_preview_shared.remove_buffer(&path);
        }
        self.code
            .tabs
            .retain(|tab| !targets.iter().any(|target| target == &tab.key));
        if active_closed {
            self.code.active_tab = self.code.tabs.last().map(|tab| tab.key.clone());
            self.code.file_error = None;
        }
        self.reveal_active_code_tab();
        self.sync_code_media_for_active_tab(cx);
        self.stop_code_live_preview_if_unused();
        eprintln!(
            "[code] close tabs scope={scope:?} by={key} remaining={}",
            self.code.tabs.len()
        );
        cx.notify();
    }
}
