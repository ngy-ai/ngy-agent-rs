//! 编辑区：页签条、当前文件的编辑器和空态。支持 Ctrl+S 保存、Ctrl+W 关页签，
//! 未保存的页签在标题上带一个点、状态栏写「未保存」。

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::tab::{Tab as StyledTab, TabBar};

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
            .find(|tab| code_tab_matches_path(&root, &tab.path, path))
            .map(|tab| tab.path.clone());
        if let Some(existing) = existing {
            self.code.active_tab = Some(existing);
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
                path: path.to_string(),
                saved: String::new(),
                content: CodeTabContent::Media(media),
                size,
                pinned: false,
                open_mode: CodeOpenMode::Text,
                editor_subscription: None,
            });
            self.code.active_tab = Some(path.to_string());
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
                        path: path.to_string(),
                        saved: String::new(),
                        content: CodeTabContent::Binary,
                        size: file.size,
                        pinned: false,
                        open_mode: CodeOpenMode::Text,
                        editor_subscription: None,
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
                    let editor_subscription =
                        cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
                            if matches!(event, InputEvent::Change) {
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
                        path: path.to_string(),
                        saved: file.content,
                        content: CodeTabContent::Text { editor },
                        size: file.size,
                        pinned: false,
                        open_mode,
                        editor_subscription: Some(editor_subscription),
                    });
                }
                self.code.active_tab = Some(path.to_string());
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

    pub(crate) fn close_code_tab_path(&mut self, path: &str, cx: &mut Context<Self>) {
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
        self.sync_code_media_for_active_tab(cx);
        self.stop_code_live_preview_if_unused();
        eprintln!("[code] close tab {path}");
    }

    pub(crate) fn close_active_code_tab(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.code.active_tab.clone() else {
            return;
        };
        self.close_code_tab_path(&path, cx);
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
        self.sync_code_media_for_active_tab(cx);
        self.stop_code_live_preview_if_unused();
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
                if !code_open_mode_available(new, tab.open_mode) {
                    tab.open_mode = CodeOpenMode::Text;
                }
            }
        }
        if self.code.active_tab.as_deref() == Some(old) {
            self.code.active_tab = Some(new.to_string());
        }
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
        match code_write(&root, &path, &value) {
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
            // ADR-180：系统文件拖进编辑区时打开文件；`.drag_over` 只在指针悬停
            // 编辑区且拖的是 `ExternalPaths` 时加一层淡底色作为落点提示。
            .on_drop::<ExternalPaths>(move |paths, window, cx| {
                let target = drop_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.drop_code_files(paths, window, cx);
                });
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_highlight));
        if !self.code.tabs.is_empty() {
            // 页签条用 gpui-kit 的 TabBar（TabVariant::Tab，ADR-141）：组件自带
            // 单行横向滚动、当前页签聚焦与方向键切换、右键菜单按页签索引分发；
            // 外层仍覆写细横向滚动条，与既有观感一致。
            let active_index = self
                .code
                .active_tab
                .as_deref()
                .and_then(|active| self.code.tabs.iter().position(|tab| tab.path == active))
                .unwrap_or(0);
            let menu_states = std::rc::Rc::new(
                self.code
                    .tabs
                    .iter()
                    .map(|tab| {
                        crate::pages::code::tab_menu::CodeTabMenuState::collect(self, cx, tab)
                    })
                    .collect::<Vec<_>>(),
            );
            let menu_weak = cx.weak_entity();
            let mut tab_bar = TabBar::new("code-tabs-strip")
                .flex_1()
                .min_w(px(0.))
                .selected_index(active_index)
                .track_scroll(&self.code.tabs_scroll)
                .context_menu(move |ix, menu, window, cx| {
                    let Some(state) = menu_states.get(ix).cloned() else {
                        return menu;
                    };
                    crate::pages::code::tab_menu::fill_code_tab_menu(
                        menu,
                        window,
                        cx,
                        menu_weak.clone(),
                        state,
                    )
                });
            for tab in &self.code.tabs {
                tab_bar = tab_bar.child(self.code_editor_tab(cx, theme, tab));
            }
            let tabs = h_flex()
                .relative()
                .flex_1()
                .min_w(px(0.))
                .overflow_x_hidden()
                .child(tab_bar)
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
            let active_text = self.active_tab_ref().and_then(|tab| match &tab.content {
                CodeTabContent::Text { editor } => {
                    Some(code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved))
                }
                _ => None,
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
                        let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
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
                            let mut menu = menu.min_w(px(180.)).max_h(px(320.)).scrollable(true);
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
                                            this.sync_code_media_for_active_tab(cx);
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
                CodeTabContent::Archive(view) => {
                    self.code_archive_view(cx, theme, tab, view)
                }
                CodeTabContent::Binary => self.code_binary_view(cx, theme, tab),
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

    fn code_editor_tab(&self, cx: &mut Context<Self>, theme: &Theme, tab: &CodeTab) -> StyledTab {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let active = self.code.active_tab.as_deref() == Some(tab.path.as_str());
        let dirty = match &tab.content {
            CodeTabContent::Text { editor } => {
                code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved)
            }
            _ => false,
        };
        let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
        let select_target = weak.clone();
        let select_path = tab.path.clone();
        let close_target = weak;
        let close_path = tab.path.clone();
        StyledTab::new()
            .flex_shrink_0()
            .max_w(gpui_kit::relative(1.))
            .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
            .aria_label(name.clone())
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
                    })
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
                                    this.close_code_tab_path(&path, cx);
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .on_click(move |_, _, app| {
                let target = select_target.clone();
                let path = select_path.clone();
                let _ = target.update(app, |this, cx| {
                    this.code.active_tab = Some(path);
                    this.reveal_active_code_tab();
                    this.sync_code_media_for_active_tab(cx);
                    cx.notify();
                });
            })
    }
}
