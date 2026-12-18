//! 编辑区：页签条、当前文件的编辑器和空态。支持 Ctrl+S 保存、Ctrl+W 关页签，
//! 未保存的页签在标题上带一个点、状态栏写「未保存」。

use super::open_with::code_open_modes_for_path_with;
use crate::*;
use gpui_kit::Focusable as _;

impl Shell {
    pub(crate) fn active_tab_ref(&self) -> Option<&CodeTab> {
        let active = self.code.active_tab.as_deref()?;
        self.code.tabs.iter().find(|tab| tab.key == active)
    }

    /// 把当前页签滚动到页签条的可见区域（VS Code 的 tab 条行为）：打开、
    /// 切换、关闭、固定排序之后都调用，当前页签不会被留在视口外面。
    pub(crate) fn reveal_active_code_tab(&mut self) {
        let Some(active) = self.code.active_tab.as_deref() else {
            return;
        };
        let Some(index) = self.code.tabs.iter().position(|tab| tab.key == active) else {
            return;
        };
        self.code.tabs_scroll.scroll_to_item(index);
    }

    pub(crate) fn open_code_file(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // `path` 既可以是工作区相对路径，也可以是工作区外文件的绝对路径（ADR-181；
        // 后者只在确认层放行后才会走到这里）：资源管理器只有工作区那棵树，不去定位它。
        let outside = code_path_is_outside(path);
        let Some(root) = self.code.root.clone() else {
            return;
        };
        if !outside {
            self.code.explorer.active = Some(path.to_string());
            self.reveal_code_in_explorer(path, cx);
        }
        // 切换工作区后旧页签是绝对路径（ADR-185）：按解析后的绝对路径判重，
        // 切回旧工作区再点同名文件时激活原页签，而不是再开一份。
        let existing = self
            .code
            .tabs
            .iter()
            .find(|tab| {
                !tab.checkpoint_view
                    && !code_tab_is_untitled(tab)
                    && !code_tab_is_web(tab)
                    && code_tab_matches_path(&root, &tab.path, path)
            })
            .map(|tab| tab.key.clone());
        if let Some(existing) = existing {
            self.code.active_tab = Some(existing);
            self.show_workbench_file_pane();
            self.code.file_error = None;
            self.reveal_active_code_tab();
            self.sync_code_media_for_active_tab(cx);
            cx.notify();
            return;
        }
        let size = code_stat(&root, path).map(|stat| stat.size).unwrap_or(0);
        // 图片 / 音视频不读成文本（源 `useCodeFiles` 同样先认扩展名）：二进制
        // 字节进了编辑器只会被 415 拒绝，媒体卡片拿的是路径而不是内容。
        if let Some(media) = code_media_kind_for_path(path) {
            eprintln!("[code] open media {path} ({media:?}, {size} bytes)");
            self.code.tabs.push(CodeTab {
                key: path.to_string(),
                path: path.to_string(),
                saved: String::new(),
                content: CodeTabContent::Media(media),
                size,
                pinned: false,
                open_mode: CodeOpenMode::Text,
                editor_subscription: None,
                read_only: false,
                checkpoint_view: false,
            });
            self.code.active_tab = Some(path.to_string());
            self.show_workbench_file_pane();
            self.code.file_error = None;
            self.code.notice = None;
            self.reveal_active_code_tab();
            self.sync_code_media_for_active_tab(cx);
            cx.notify();
            return;
        }
        // `.pak` / `.asar` are only hints. The bytes decide: a pack that fails
        // its own index checks falls through to the text / binary path below
        // (ADR-190).
        if code_is_archive_path(path)
            && let Some(absolute) = self.code_media_abs_path(path)
        {
            match archive_rs::open(&absolute) {
                Ok(Some(listing)) => {
                    eprintln!(
                        "[code] open archive {path} ({:?}, {} entries, {} bytes)",
                        listing.format,
                        listing.entries.len(),
                        listing.file_size
                    );
                    self.push_code_archive_tab(path, listing, size, window, cx);
                    return;
                }
                Ok(None) => {
                    eprintln!("[code] {path}: no pak/asar signature, using text/binary path")
                }
                Err(error) => eprintln!("[code] open archive {path} failed: {error}"),
            }
        }
        match code_read(&root, path) {
            Ok(file) => {
                if file.binary {
                    // 二进制 / 非 UTF-8：不把有损解码塞进编辑器，改为文件信息卡
                    // （ADR-201）。大小仍然不设门槛，打开失败只可能是物理限制。
                    eprintln!("[code] open binary file {path} ({} bytes)", file.size);
                    self.code.tabs.push(CodeTab {
                        key: path.to_string(),
                        path: path.to_string(),
                        saved: String::new(),
                        content: CodeTabContent::Binary,
                        size: file.size,
                        pinned: false,
                        open_mode: CodeOpenMode::Text,
                        editor_subscription: None,
                        read_only: false,
                        checkpoint_view: false,
                    });
                } else {
                    // 大小不设门槛（ADR-191）：能读进内存就交给编辑器；超大文本
                    // 只是关掉高亮 / 折行，仍然可编辑。
                    let profile = code_editor_profile(path, file.size);
                    let content = file.content.clone();
                    let editor = cx.new(|cx| {
                        let state = EditorState::new(window, cx)
                            .folding(profile.folding)
                            .soft_wrap(profile.soft_wrap)
                            .default_value(content.clone());
                        if profile.language != "plaintext" {
                            state.language(profile.language)
                        } else {
                            state
                        }
                    });
                    eprintln!(
                        "[code] open file {path} ({} bytes, {})",
                        file.size, profile.language
                    );
                    let live_editor = editor.clone();
                    let live_state = self.code.live_preview_shared.clone();
                    let editor_subscription =
                        cx.subscribe(&editor, move |this, _, event: &InputEvent, cx| {
                            if matches!(event, InputEvent::Change) {
                                this.sync_code_live_preview_editor_buffer(
                                    &live_editor,
                                    &live_state,
                                    cx,
                                );
                                cx.notify();
                            }
                        });
                    let mut open_mode = self.default_code_open_mode(path);
                    if open_mode == CodeOpenMode::LivePreview {
                        if code_path_is_outside(path) {
                            open_mode = CodeOpenMode::Text;
                        } else if let Some(root) = self.code.root.clone() {
                            if self.ensure_code_live_preview_watch(&root, cx).is_err() {
                                open_mode = CodeOpenMode::HtmlPreview;
                            }
                        } else {
                            open_mode = CodeOpenMode::Text;
                        }
                    }
                    self.code.tabs.push(CodeTab {
                        key: path.to_string(),
                        path: path.to_string(),
                        saved: file.content,
                        content: CodeTabContent::Text { editor },
                        size: file.size,
                        pinned: false,
                        open_mode,
                        editor_subscription: Some(editor_subscription),
                        read_only: false,
                        checkpoint_view: false,
                    });
                }
                self.code.active_tab = Some(path.to_string());
                self.show_workbench_file_pane();
                self.code.file_error = None;
                self.code.notice = None;
                let active_mode = self.active_tab_ref().map(|tab| tab.open_mode);
                if matches!(
                    active_mode,
                    Some(CodeOpenMode::HtmlPreview | CodeOpenMode::LivePreview)
                ) {
                    self.ensure_code_html_preview(window, cx);
                }
                if active_mode == Some(CodeOpenMode::LivePreview)
                    && let Some(preview) = &self.code.html_preview
                {
                    preview.clear_loaded_url();
                }
                self.reveal_active_code_tab();
                self.sync_code_media_for_active_tab(cx);
            }
            Err(error) => {
                eprintln!("[code] open file {path} failed: {}", error.detail);
                self.code.file_error = Some(error.detail);
            }
        }
        cx.notify();
    }

    /// 从系统资源管理器拖进编辑区的文件（ADR-180）：目录跳过；工作区内文件按
    /// 相对路径立即打开；工作区外文件交给确认层（ADR-181）——用户点「打开」前
    /// 不读、不放页签。
    pub(crate) fn drop_code_files(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        let files: Vec<PathBuf> = paths
            .paths()
            .into_iter()
            .filter(|dropped| !dropped.is_dir())
            .map(|dropped| dropped.to_path_buf())
            .collect();
        let (inside, outside) = code_drop_plan(&root, &files);
        let mut touched = false;
        for relative in inside {
            eprintln!("[code] drop open {relative}");
            self.open_code_file(&relative, window, cx);
            touched = true;
        }
        if !outside.is_empty() {
            self.request_open_outside_files(outside, window, cx);
            touched = true;
        }
        if touched {
            cx.notify();
        }
    }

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

    pub(crate) fn rename_code_tab(&mut self, old: &str, new: &str) {
        let new_modes = code_open_modes_for_path_with(new, &self.open_with_suffixes);
        for tab in &mut self.code.tabs {
            if tab.checkpoint_view {
                continue;
            }
            if tab.path == old {
                tab.path = new.to_string();
                if tab.key == old {
                    tab.key = new.to_string();
                }
                if !new_modes.contains(&tab.open_mode) {
                    tab.open_mode = CodeOpenMode::Text;
                }
            }
        }
        if self.code.active_tab.as_deref() == Some(old) {
            self.code.active_tab = Some(new.to_string());
        }
        self.code.live_preview_shared.rename_buffer(old, new);
        self.stop_code_live_preview_if_unused();
        let new_abs = self.code_media_abs_path(new);
        if let Some(session) = self.code.media.as_mut()
            && session.path == old
        {
            session.path = new.to_string();
            if let Some(absolute) = new_abs {
                session.absolute_path = absolute;
            }
        }
    }

    pub(crate) fn save_active_code_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self
            .code
            .tabs
            .iter()
            .position(|tab| Some(tab.key.as_str()) == self.code.active_tab.as_deref())
        else {
            return;
        };
        if self.code.tabs[index].read_only {
            return;
        }
        let (key, path, value) = {
            let tab = &self.code.tabs[index];
            let CodeTabContent::Text { editor } = &tab.content else {
                return;
            };
            (
                tab.key.clone(),
                tab.path.clone(),
                editor.read(cx).value().to_string(),
            )
        };
        if code_tab_is_untitled(&self.code.tabs[index]) {
            self.begin_save_untitled_code_tab(&key, &value, window, cx);
            return;
        }
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match code_write(&root, &path, &value) {
            Ok(written) => {
                self.code.tabs[index].saved = value;
                self.code.live_preview_shared.remove_buffer(&path);
                self.code.file_error = None;
                eprintln!("[code] saved {path} ({} bytes)", written.size);
            }
            Err(error) => {
                eprintln!("[code] save {path} failed: {}", error.detail);
                self.code.file_error = Some(format!(
                    "{} {}",
                    tr(self.lang, "codeFileSaveFailed"),
                    error.detail
                ));
            }
        }
        cx.notify();
    }

    pub(crate) fn code_editor_pane(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        self.hide_inactive_code_web_views();
        let drop_target = cx.weak_entity();
        let shortcut_target = cx.weak_entity();
        let drop_highlight = theme.primary.opacity(0.08);
        let mut pane = v_flex()
            .id("code-editor-pane")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            // Ctrl+W 只作用于文件编辑区：焦点在编辑器正文或预览 / 图片 / diff 上时
            // 关闭当前页签；终端、搜索框和智能体输入框里的 Ctrl+W 不经过这里。
            .on_key_down(move |event, window, app| {
                let modifiers = event.keystroke.modifiers;
                if !(modifiers.control || modifiers.platform) {
                    return;
                }
                if !event.keystroke.key.eq_ignore_ascii_case("w") {
                    return;
                }
                let target = shortcut_target.clone();
                let closed = target
                    .update(app, |this, cx| {
                        if this.code.active_tab.is_none() {
                            return false;
                        }
                        this.close_active_code_tab(window, cx);
                        true
                    })
                    .unwrap_or(false);
                if closed {
                    app.stop_propagation();
                }
            })
            // ADR-180：系统文件拖进编辑区时打开文件；`.drag_over` 只在指针悬停
            // 编辑区且拖的是 `ExternalPaths` 时加一层淡底色作为落点提示。
            .on_drop::<ExternalPaths>(move |paths, window, cx| {
                let target = drop_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.drop_code_files(paths, window, cx);
                });
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_highlight));
        // 非文本正文（预览 / 图片 / 二进制信息卡 / diff）没有自己的焦点句柄：
        // 点进这些区域时由 GPUI 的 `track_focus` 自动把焦点放到编辑区容器上，
        // Ctrl+W 才会继续生效；正文编辑器等可聚焦子元素会自己接管焦点。
        if let Some(focus) = self.code.file_editor_focus.as_ref() {
            pane = pane.track_focus(focus);
        }
        if !self.code.tabs.is_empty() {
            pane = pane.child(self.code_editor_tabs(cx, theme));
            if let Some(tab) = self.active_tab_ref() {
                pane = pane.child(self.code_breadcrumbs_bar(cx, theme, tab));
            }
        }
        if let Some(error) = &self.code.file_error {
            pane = pane.child(
                div()
                    .px_2()
                    .py_1()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }
        let body = match self.active_tab_ref() {
            Some(tab) => match &tab.content {
                CodeTabContent::Text { editor } => self.code_text_body(cx, theme, tab, editor),
                CodeTabContent::Media(kind) => self.code_media_view(cx, theme, tab, *kind),
                CodeTabContent::Archive(view) => self.code_archive_view(cx, theme, tab, view),
                CodeTabContent::Binary => self.code_binary_view(cx, theme, tab),
                CodeTabContent::Web(web) => self.code_web_tab_body(theme, tab, web),
                CodeTabContent::Diff { state, notice } => {
                    self.code_task_diff_view(cx, theme, state, notice.as_deref())
                }
            },
            None => v_flex()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "codeEditorEmptyTitle")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "codeEditorEmptyHint")),
                )
                .into_any_element(),
        };
        pane.child(body).into_any_element()
    }
}
