//! 编辑区：页签条、当前文件的编辑器和空态。支持 Ctrl+S 保存、Ctrl+W 关页签，
//! 未保存的页签在标题上带一个点、状态栏写「未保存」。

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;

use crate::*;

impl Shell {
    pub(crate) fn active_tab_ref(&self) -> Option<&CodeTab> {
        let active = self.code.active_tab.as_deref()?;
        self.code.tabs.iter().find(|tab| tab.path == active)
    }

    /// 把当前页签滚动到页签条的可见区域（VS Code 的 tab 条行为）：打开、
    /// 切换、关闭、固定排序之后都调用，当前页签不会被留在视口外面。
    pub(crate) fn reveal_active_code_tab(&mut self) {
        let Some(active) = self.code.active_tab.as_deref() else {
            return;
        };
        let Some(index) = self.code.tabs.iter().position(|tab| tab.path == active) else {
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
        self.code.explorer.active = Some(path.to_string());
        self.reveal_code_in_explorer(path, cx);
        if self.code.tabs.iter().any(|tab| tab.path == path) {
            self.code.active_tab = Some(path.to_string());
            self.code.file_error = None;
            self.reveal_active_code_tab();
            cx.notify();
            return;
        }
        let Some(root) = self.code.root.clone() else {
            return;
        };
        let size = code_rs::stat_file(&root, path)
            .map(|stat| stat.size)
            .unwrap_or(0);
        // 图片 / 音视频不读成文本（源 `useCodeFiles` 同样先认扩展名）：二进制
        // 字节进了编辑器只会被 415 拒绝，媒体卡片拿的是路径而不是内容。
        if let Some(media) = code_media_kind_for_path(path) {
            eprintln!("[code] open media {path} ({media:?}, {size} bytes)");
            self.code.tabs.push(CodeTab {
                path: path.to_string(),
                saved: String::new(),
                content: CodeTabContent::Media(media),
                size,
                pinned: false,
            });
            self.code.active_tab = Some(path.to_string());
            self.code.file_error = None;
            self.code.notice = None;
            self.reveal_active_code_tab();
            cx.notify();
            return;
        }
        let language = code_grammar_for_path(path);
        match code_rs::read_file(&root, path) {
            Ok(file) => {
                if file.truncated {
                    eprintln!("[code] open file {path} blocked: too large ({} bytes)", file.size);
                    self.code.tabs.push(CodeTab {
                        path: path.to_string(),
                        saved: String::new(),
                        content: CodeTabContent::Blocked(CodeBlockedReason::TooLarge),
                        size,
                        pinned: false,
                    });
                    self.code.active_tab = Some(path.to_string());
                    self.code.file_error = None;
                    self.reveal_active_code_tab();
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
                    content: CodeTabContent::Text { editor },
                    size,
                    pinned: false,
                });
                self.code.active_tab = Some(path.to_string());
                self.code.file_error = None;
                self.code.notice = None;
                self.reveal_active_code_tab();
            }
            Err(error) => {
                // 415（二进制）/ 413（过大）是编辑器拒绝，不是打开失败：源里
                // 同样留下一个显示文件信息的页签，而不是回到上一个文件。
                let blocked = match error.status {
                    413 => Some(CodeBlockedReason::TooLarge),
                    415 => Some(CodeBlockedReason::Binary),
                    _ => None,
                };
                if let Some(reason) = blocked {
                    eprintln!("[code] open file {path} blocked: {reason:?} ({size} bytes)");
                    self.code.tabs.push(CodeTab {
                        path: path.to_string(),
                        saved: String::new(),
                        content: CodeTabContent::Blocked(reason),
                        size,
                        pinned: false,
                    });
                    self.code.active_tab = Some(path.to_string());
                    self.code.file_error = None;
                    self.code.notice = None;
                    self.reveal_active_code_tab();
                } else {
                    eprintln!("[code] open file {path} failed: {}", error.detail);
                    self.code.file_error = Some(error.detail);
                }
            }
        }
        cx.notify();
    }

    /// 从系统资源管理器拖进编辑区的文件（ADR-179）：按工作区相对路径走同一条
    /// `open_code_file`；目录跳过，工作区外的文件不打开并在编辑区上方给出提示。
    pub(crate) fn drop_code_files(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        let mut outside = false;
        let mut touched = false;
        for dropped in paths.paths() {
            if dropped.is_dir() {
                continue;
            }
            match code_rs::relative_from_absolute(&root, dropped) {
                Some(relative) => {
                    eprintln!("[code] drop open {relative}");
                    self.open_code_file(&relative, window, cx);
                    touched = true;
                }
                None => outside = true,
            }
        }
        if outside {
            self.code.file_error = Some(tr(self.lang, "codeDropOutsideWorkspace").to_string());
            touched = true;
        }
        if touched {
            cx.notify();
        }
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
        self.reveal_active_code_tab();
        eprintln!("[code] close tab {path}");
    }

    pub(crate) fn close_active_code_tab(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.code.active_tab.clone() else {
            return;
        };
        self.close_code_tab_path(&path);
        cx.notify();
    }

    /// 右键菜单的「固定 / 取消固定」（ADR-136）：翻转后按固定优先稳定重排，
    /// 固定页签落在页签条左侧，原来的相对顺序不变。
    pub(crate) fn toggle_code_tab_pin(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.code.tabs.iter_mut().find(|tab| tab.path == path) else {
            return;
        };
        tab.pinned = !tab.pinned;
        let pinned = tab.pinned;
        self.code.tabs.sort_by_key(|tab| !tab.pinned);
        self.reveal_active_code_tab();
        eprintln!("[code] pin tab {path} -> {pinned}");
        cx.notify();
    }

    /// 批量关闭：关闭其它 / 左侧 / 右侧 / 全部（固定页签不在此列，由
    /// `code_tab_close_targets` 决定）。当前页签被关掉时退回剩余最后一个，与源
    /// `useCodeFiles.js::closePaths` 的落点一致。
    pub(crate) fn close_code_tabs_with(
        &mut self,
        path: &str,
        scope: CodeTabCloseScope,
        cx: &mut Context<Self>,
    ) {
        let tabs: Vec<(String, bool)> = self
            .code
            .tabs
            .iter()
            .map(|tab| (tab.path.clone(), tab.pinned))
            .collect();
        let Some(index) = tabs.iter().position(|(known, _)| known == path) else {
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
        self.code
            .tabs
            .retain(|tab| !targets.iter().any(|target| target == &tab.path));
        if active_closed {
            self.code.active_tab = self.code.tabs.last().map(|tab| tab.path.clone());
            self.code.file_error = None;
        }
        self.reveal_active_code_tab();
        eprintln!(
            "[code] close tabs scope={scope:?} by={path} remaining={}",
            self.code.tabs.len()
        );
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
        if self.code.preview_path.as_deref() == Some(old) {
            self.code.preview_path = Some(new.to_string());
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
            let CodeTabContent::Text { editor } = &tab.content else {
                return;
            };
            (tab.path.clone(), editor.read(cx).value().to_string())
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
        let drop_target = cx.weak_entity();
        let drop_highlight = theme.primary.opacity(0.08);
        let mut pane = v_flex()
            .id("code-editor-pane")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            // ADR-179：系统文件拖进编辑区时打开文件；`.drag_over` 只在指针悬停
            // 编辑区且拖的是 `ExternalPaths` 时加一层淡底色作为落点提示。
            .on_drop::<ExternalPaths>(move |paths, window, cx| {
                let target = drop_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.drop_code_files(paths, window, cx);
                });
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_highlight));
        if !self.code.tabs.is_empty() {
            // 页签条照 VS Code（ADR-140）：固定单行、横向可滚动，当前页签自动
            // 滚进视口；溢出时底部有细滚动条，滚轮由 gpui 映射到横轴。
            let mut strip = h_flex()
                .id("code-tabs-strip")
                .items_center()
                .gap_1()
                .w_full()
                .min_w(px(0.))
                .pb(px(4.))
                .overflow_x_scroll()
                .track_scroll(&self.code.tabs_scroll);
            for tab in &self.code.tabs {
                strip = strip.child(self.code_editor_tab(cx, theme, tab));
            }
            let tabs = h_flex()
                .relative()
                .flex_1()
                .min_w(px(0.))
                .overflow_x_hidden()
                .child(strip)
                .child(
                    Scrollbar::horizontal(&self.code.tabs_scroll)
                        .mode(ScrollbarMode::Always)
                        .styles(|styles| {
                            styles
                                .thumb(|thumb| thumb.width(px(3.)).inset(px(1.)).radius(px(2.)))
                                .thumb_hover(|thumb| {
                                    thumb.width(px(4.)).inset(px(1.)).radius(px(2.))
                                })
                                .thumb_active(|thumb| {
                                    thumb.width(px(4.)).inset(px(1.)).radius(px(2.))
                                })
                        }),
                );
            let mut bar = h_flex()
                .items_center()
                .gap_0()
                .px_1()
                .pt_1()
                .w_full()
                .flex_shrink_0()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.tab_bar)
                .child(tabs);
            let save_target = cx.weak_entity();
            if let Some(controls) = self.code_doc_preview_controls(cx) {
                bar = bar.child(controls);
            }
            let active_text = self.active_tab_ref().and_then(|tab| match &tab.content {
                CodeTabContent::Text { editor } => {
                    Some(code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved))
                }
                CodeTabContent::Media(_) | CodeTabContent::Blocked(_) => None,
            });
            if let Some(dirty) = active_text {
                bar = bar.child(
                    Button::new("code-editor-save")
                        .ghost()
                        .small()
                        .icon(IconName::Save)
                        .tooltip(tr(lang, "codeSaveShortcut"))
                        .when(dirty, |button| button.primary())
                        .on_click(move |_, _, cx| {
                            let target = save_target.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.save_active_code_tab(cx);
                            });
                        }),
                );
            }
            let others: Vec<(String, String)> = {
                let active = self.code.active_tab.as_deref();
                self.code
                    .tabs
                    .iter()
                    .filter(|tab| Some(tab.path.as_str()) != active)
                    .map(|tab| {
                        let name = tab
                            .path
                            .rsplit('/')
                            .next()
                            .unwrap_or(&tab.path)
                            .to_string();
                        (tab.path.clone(), name)
                    })
                    .collect()
            };
            if !others.is_empty() {
                // 页签窄到省略后靠这枚菜单列出其它页签直接切换；只列出非当前页签。
                let others = std::rc::Rc::new(others);
                let menu_target = cx.weak_entity();
                bar = bar.child(
                    Button::new("code-editor-tabs-menu")
                        .ghost()
                        .small()
                        .icon(IconName::Ellipsis)
                        .tooltip(tr(lang, "codeEditorTabs"))
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            let mut menu = menu
                                .min_w(px(180.))
                                .max_h(px(320.))
                                .scrollable(true);
                            for (path, name) in others.iter() {
                                let target = menu_target.clone();
                                let path = path.clone();
                                menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                                    move |_, _, cx| {
                                        let target = target.clone();
                                        let path = path.clone();
                                        let _ = target.update(cx, |this, cx| {
                                            this.code.active_tab = Some(path);
                                            this.reveal_active_code_tab();
                                            cx.notify();
                                        });
                                    },
                                ));
                            }
                            menu
                        }),
                );
            }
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
            Some(tab) => match &tab.content {
                CodeTabContent::Text { editor } => {
                    if let Some(preview) = self.code_doc_preview_body(cx, theme, tab) {
                        preview
                    } else {
                        div()
                            .flex_1()
                            .min_h(px(0.))
                            .min_w(px(0.))
                            .w_full()
                            .child(Editor::new(editor).w_full().h_full())
                            .into_any_element()
                    }
                }
                CodeTabContent::Media(kind) => {
                    self.code_media_view(cx, theme, tab, *kind)
                }
                CodeTabContent::Blocked(reason) => {
                    self.code_blocked_view(cx, theme, tab, *reason)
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

    fn code_editor_tab(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
    ) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let active = self.code.active_tab.as_deref() == Some(tab.path.as_str());
        let dirty = match &tab.content {
            CodeTabContent::Text { editor } => {
                code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved)
            }
            CodeTabContent::Media(_) | CodeTabContent::Blocked(_) => false,
        };
        let menu_weak = cx.weak_entity();
        let menu_state = crate::pages::code::tab_menu::CodeTabMenuState::collect(self, cx, tab);
        let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
        let select_target = weak.clone();
        let select_path = tab.path.clone();
        let close_target = weak;
        let close_path = tab.path.clone();
        let hover_bg = if active {
            theme.tab_active
        } else {
            theme.secondary_hover
        };
        h_flex()
            .id(SharedString::from(format!("code-tab-{}", tab.path)))
            .relative()
            .items_center()
            .gap_0()
            // 关闭按钮自己占 24×24（12px 图标居中，右侧已含 6px 内空），
            // 页签右边再留 8px 就叠成 14px 空白；这里只留 2px，视觉上
            // 与左边 8px 的内边距齐平。
            .pl_2()
            .pr(px(2.))
            .py(px(3.))
            .rounded_md()
            .flex_shrink_0()
            .max_w(gpui_kit::relative(1.))
            .text_color(if active {
                theme.tab_active_foreground
            } else {
                theme.tab_foreground
            })
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .min_w(px(0.))
                    .child(
                        Icon::new(IconName::FileText)
                            .size(px(12.))
                            .text_color(if active {
                                theme.tab_active_foreground
                            } else {
                                theme.muted_foreground
                            }),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .text_xs()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            // 字重挂在标题自己身上，不挂在这一行：`context_menu` 是行的子元素，
                            // 菜单 prepaint 时会继承行的文字样式，挂行上整张右键菜单都会加粗。
                            .when(active, |this| this.font_weight(FontWeight::SEMIBOLD))
                            .child(name),
                    )
                    .when(tab.pinned, |el| {
                        el.child(
                            Icon::new(IconName::Pin)
                                .size(px(11.))
                                .text_color(theme.muted_foreground),
                        )
                    })
                    .when(dirty, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("\u{25cf}"),
                        )
                    }),
            )
            .child(
                Button::new(SharedString::from(format!("code-tab-close-{}", tab.path)))
                    .ghost()
                    .small()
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
            .when(active, |el| {
                // 激活页签的底色与顶边强调线（选中页签悬停不改变底色）。
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(2.))
                        .right(px(2.))
                        .h(px(2.))
                        .rounded_full()
                        .bg(theme.primary),
                )
                .bg(theme.tab_active)
            })
            .click_with(theme, hover_bg, move |_, _, app| {
                let target = select_target.clone();
                let path = select_path.clone();
                let _ = target.update(app, |this, cx| {
                    this.code.active_tab = Some(path);
                    this.reveal_active_code_tab();
                    cx.notify();
                });
            })
            .context_menu(move |menu, window, cx| {
                crate::pages::code::tab_menu::fill_code_tab_menu(
                    menu,
                    window,
                    cx,
                    menu_weak.clone(),
                    menu_state.clone(),
                )
            })
            .into_any_element()
    }
}
