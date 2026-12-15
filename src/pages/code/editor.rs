//! 编辑区：页签条、当前文件的编辑器和空态。支持 Ctrl+S 保存、Ctrl+W 关页签，
//! 未保存的页签在标题上带一个点、状态栏写「未保存」。

use gpui_kit::assets::IconName;

use crate::*;

impl Shell {
    pub(crate) fn active_tab_ref(&self) -> Option<&CodeTab> {
        let active = self.code.active_tab.as_deref()?;
        self.code.tabs.iter().find(|tab| tab.path == active)
    }

    pub(crate) fn open_code_file(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.code.explorer.active = Some(path.to_string());
        self.reveal_code_in_explorer(path, cx);
        if self.code.tabs.iter().any(|tab| tab.path == path) {
            self.code.active_tab = Some(path.to_string());
            self.code.file_error = None;
            cx.notify();
            return;
        }
        let Some(root) = self.code.root.clone() else {
            return;
        };
        let language = code_language_for_path(path);
        match code_rs::read_file(&root, path) {
            Ok(file) => {
                if file.truncated {
                    eprintln!("[code] open file {path} blocked: too large ({} bytes)", file.size);
                    self.code.file_error =
                        Some(tr(self.lang, "codeBlockedTooLarge").to_string());
                    cx.notify();
                    return;
                }
                let content = file.content.clone();
                let editor = cx.new(|cx| {
                    let state = EditorState::new(window, cx)
                        .folding(true)
                        .default_value(content.clone());
                    if language != "plaintext" {
                        state.language(language)
                    } else {
                        state
                    }
                });
                eprintln!(
                    "[code] open file {path} ({} bytes, {language})",
                    file.size
                );
                self.code.tabs.push(CodeTab {
                    path: path.to_string(),
                    saved: file.content,
                    editor,
                });
                self.code.active_tab = Some(path.to_string());
                self.code.file_error = None;
                self.code.notice = None;
            }
            Err(error) => {
                eprintln!("[code] open file {path} failed: {}", error.detail);
                let message = match error.status {
                    413 => tr(self.lang, "codeBlockedTooLarge").to_string(),
                    415 => tr(self.lang, "codeBlockedBinary").to_string(),
                    _ => error.detail,
                };
                self.code.file_error = Some(message);
            }
        }
        cx.notify();
    }

    pub(crate) fn close_code_tab_path(&mut self, path: &str) {
        let Some(index) = self.code.tabs.iter().position(|tab| tab.path == path) else {
            return;
        };
        self.code.tabs.remove(index);
        if self.code.active_tab.as_deref() == Some(path) {
            let next = self
                .code
                .tabs
                .get(index.saturating_sub(1))
                .or_else(|| self.code.tabs.first())
                .map(|tab| tab.path.clone());
            self.code.active_tab = next;
        }
        self.code.file_error = None;
        eprintln!("[code] close tab {path}");
    }

    pub(crate) fn close_active_code_tab(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.code.active_tab.clone() else {
            return;
        };
        self.close_code_tab_path(&path);
        cx.notify();
    }

    pub(crate) fn rename_code_tab(&mut self, old: &str, new: &str) {
        for tab in &mut self.code.tabs {
            if tab.path == old {
                tab.path = new.to_string();
            }
        }
        if self.code.active_tab.as_deref() == Some(old) {
            self.code.active_tab = Some(new.to_string());
        }
    }

    pub(crate) fn save_active_code_tab(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self
            .code
            .tabs
            .iter()
            .position(|tab| Some(tab.path.as_str()) == self.code.active_tab.as_deref())
        else {
            return;
        };
        let (path, value) = {
            let tab = &self.code.tabs[index];
            (tab.path.clone(), tab.editor.read(cx).value().to_string())
        };
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match code_rs::write_file(&root, &path, &value) {
            Ok(written) => {
                self.code.tabs[index].saved = value;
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
        let mut pane = v_flex()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full();
        if !self.code.tabs.is_empty() {
            let mut bar = h_flex()
                .items_center()
                .gap_1()
                .px_1()
                .py_1()
                .w_full()
                .flex_shrink_0()
                .overflow_hidden()
                .border_b_1()
                .border_color(theme.border);
            for tab in &self.code.tabs {
                bar = bar.child(self.code_editor_tab(cx, theme, tab));
            }
            let save_target = cx.weak_entity();
            let can_save = self
                .active_tab_ref()
                .is_some_and(|tab| code_tab_dirty(tab.editor.read(cx).value().as_ref(), &tab.saved));
            bar = bar.child(div().flex_1()).child(
                Button::new("code-editor-save")
                    .ghost()
                    .compact()
                    .icon(IconName::Save)
                    .label(tr(lang, "codeFileSave"))
                    .tooltip(tr(lang, "codeSaveShortcut"))
                    .when(can_save, |button| button.primary())
                    .on_click(move |_, _, cx| {
                        let target = save_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.save_active_code_tab(cx);
                        });
                    }),
            );
            pane = pane.child(bar);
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
            Some(tab) => div()
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .w_full()
                .child(Editor::new(&tab.editor).w_full().h_full())
                .into_any_element(),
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

    fn code_editor_tab(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
    ) -> Stateful<Div> {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let active = self.code.active_tab.as_deref() == Some(tab.path.as_str());
        let dirty = code_tab_dirty(tab.editor.read(cx).value().as_ref(), &tab.saved);
        let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
        let select_target = weak.clone();
        let select_path = tab.path.clone();
        let close_target = weak;
        let close_path = tab.path.clone();
        h_flex()
            .id(SharedString::from(format!("code-tab-{}", tab.path)))
            .items_center()
            .gap_1()
            .px_2()
            .py(px(3.))
            .rounded_md()
            .flex_shrink_0()
            .when(active, |el| el.bg(theme.accent))
            .child(
                Icon::new(IconName::FileText)
                    .size(px(12.))
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .text_xs()
                    .whitespace_nowrap()
                    .child(name),
            )
            .when(dirty, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("\u{25cf}"),
                )
            })
            .child(
                Button::new(SharedString::from(format!("code-tab-close-{}", tab.path)))
                    .ghost()
                    .compact()
                    .icon(IconName::X)
                    .tooltip(tr(lang, "codeTabClose"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let target = close_target.clone();
                        let path = close_path.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.close_code_tab_path(&path);
                            cx.notify();
                        });
                    }),
            )
            .click(theme, move |_, _, app| {
                let target = select_target.clone();
                let path = select_path.clone();
                let _ = target.update(app, |this, cx| {
                    this.code.active_tab = Some(path);
                    cx.notify();
                });
            })
    }
}
