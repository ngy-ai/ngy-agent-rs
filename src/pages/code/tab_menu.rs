//! 编辑器页签的右键菜单：关闭系列、复制路径、重新打开编辑器的方式、将文件
//! 添加到聊天、在文件管理器中显示 / 在资源管理器中显示、固定与取消固定。
//!
//! 菜单挂在页签行上（`ContextMenuExt::context_menu`），打开时按渲染时算好的
//! 快照填项，动作经 `WeakEntity` 回到 `Shell`：
//! - 批量关闭（其他 / 左侧 / 右侧 / 全部）跳过固定页签，与源 `useCodeFiles.js`
//!   的关闭范围同口径；目标里有未保存页签时与源一样先弹 `codeDiscardChanges`；
//! - 重新打开方式只列窗口真实有的四条路（文本编辑器 / 图片查看器 / 媒体播放器 /
//!   系统默认应用，ADR-136）；
//! - 添加到聊天把当前编辑器页签追加成任务窗口里的文件 chip（ADR-194）。

use super::CodeView;
use crate::pages::tasks::composer_rich::ComposerMentionItem;
use crate::*;

/// 一个页签在菜单构建时需要的快照；`Clone` 是因为上下文菜单的构建闭包是 `Fn`，
/// 每次打开都要重新取一份。
#[derive(Clone)]
pub(crate) struct CodeTabMenuState {
    /// 页签唯一键（关闭 / 固定 / 批量关闭都用它）。
    pub(crate) key: String,
    /// 真实文件路径（复制路径 / 在资源管理器中显示 / 重新打开用）。
    pub(crate) path: String,
    pub(crate) root_path: String,
    pub(crate) lang: Lang,
    pub(crate) pinned: bool,
    pub(crate) index: usize,
    pub(crate) tabs: Vec<(String, bool)>,
    pub(crate) is_text: bool,
    pub(crate) dirty: bool,
    pub(crate) current: Option<CodeOpenWith>,
    /// 来自任务检查点的只读页签（diff / 已删除文件快照）：不按磁盘文件重开。
    pub(crate) checkpoint_view: bool,
    /// 未命名空白页签（ADR-232）：没有磁盘路径，复制路径 / 重开 / 显示等文件操作置灰。
    pub(crate) untitled: bool,
    /// 网页页签（ADR-238）：同样没有磁盘路径，文件操作置灰。
    pub(crate) web: bool,
}

impl CodeTabMenuState {
    pub(crate) fn collect(shell: &Shell, cx: &mut Context<Shell>, tab: &CodeTab) -> Self {
        let tabs: Vec<(String, bool)> = shell
            .code
            .tabs
            .iter()
            .map(|tab| (tab.key.clone(), tab.pinned))
            .collect();
        let index = tabs
            .iter()
            .position(|(key, _)| key == &tab.key)
            .unwrap_or(0);
        let dirty = match &tab.content {
            CodeTabContent::Text { editor } => {
                code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved)
            }
            _ => false,
        };
        let current = match &tab.content {
            CodeTabContent::Text { .. } => Some(CodeOpenWith::Text),
            CodeTabContent::Media(CodeMediaKind::Image) => Some(CodeOpenWith::Image),
            CodeTabContent::Media(_) => Some(CodeOpenWith::Media),
            CodeTabContent::Archive(_) => Some(CodeOpenWith::Archive),
            CodeTabContent::Binary | CodeTabContent::Web(_) | CodeTabContent::Diff { .. } => None,
        };
        Self {
            key: tab.key.clone(),
            path: tab.path.clone(),
            root_path: shell.code.root_path.clone(),
            lang: shell.lang,
            pinned: tab.pinned,
            index,
            tabs,
            is_text: matches!(&tab.content, CodeTabContent::Text { .. }),
            dirty,
            current,
            checkpoint_view: tab.checkpoint_view,
            untitled: code_tab_is_untitled(tab),
            web: code_tab_is_web(tab),
        }
    }
}

/// 填满一个页签的右键菜单；`ContextMenuExt::context_menu` 的回调直接把参数
/// 转进来。菜单项顺序照用户给的清单：关闭系列 → 复制路径 → 重新打开方式 →
/// 添加到聊天 → 在文件管理器中显示 / 在资源管理器中显示 → 固定。
pub(crate) fn fill_code_tab_menu(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    weak: WeakEntity<Shell>,
    state: CodeTabMenuState,
) -> PopupMenu {
    let lang = state.lang;
    let path = state.path.clone();
    let key = state.key.clone();
    let mut menu = menu.min_w(px(220.));

    // 关闭当前页签（显式操作；固定页签也允许一起关）与四个批量关闭范围。
    {
        let target = weak.clone();
        let target_key = key.clone();
        menu = menu.item(
            PopupMenuItem::new(tr(lang, "codeTabClose").to_string()).on_click(
                move |_, window, cx| {
                    let target = target.clone();
                    let target_key = target_key.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.request_close_code_tabs(vec![target_key], false, window, cx);
                    });
                },
            ),
        );
    }
    for (scope, key_id) in [
        (CodeTabCloseScope::Others, "codeTabCloseOthers"),
        (CodeTabCloseScope::Right, "codeTabCloseRight"),
        (CodeTabCloseScope::Left, "codeTabCloseLeft"),
        (CodeTabCloseScope::All, "codeTabCloseAll"),
    ] {
        let targets = code_tab_close_targets(&state.tabs, state.index, scope);
        let target = weak.clone();
        let target_key = key.clone();
        menu = menu.item(
            PopupMenuItem::new(tr(lang, key_id).to_string())
                .disabled(targets.is_empty())
                .on_click(move |_, window, cx| {
                    let target = target.clone();
                    let target_key = target_key.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.close_code_tabs_with(&target_key, scope, window, cx);
                    });
                }),
        );
    }
    menu = menu.separator();

    // 复制路径（绝对路径）与复制相对路径。工作区外页签的路径本身就是绝对路径
    // （ADR-181）：复制路径就是它；它没有工作区相对写法，那一项置灰。
    let untitled = state.untitled || state.web;
    let outside = !untitled && code_path_is_outside(&path);
    let absolute = if outside {
        path.clone()
    } else {
        absolute_code_path(&state.root_path, &path)
    };
    menu = menu.item(
        PopupMenuItem::new(tr(lang, "codeTabCopyPath").to_string())
            .disabled(untitled)
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(absolute.clone()));
            }),
    );
    let relative = path.clone();
    menu = menu.item(
        PopupMenuItem::new(tr(lang, "codeTabCopyRelativePath").to_string())
            .disabled(outside || untitled)
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(relative.clone()));
            }),
    );
    menu = menu.separator();

    // 重新打开编辑器的方式：子菜单按文件真实可用的打开方式逐项置灰 / 勾选。
    let sub_weak = weak.clone();
    let sub_path = path.clone();
    let sub_key = key.clone();
    let sub_lang = lang;
    let sub_is_text = state.is_text;
    let sub_dirty = state.dirty;
    let sub_current = state.current;
    let sub_checkpoint = state.checkpoint_view;
    let sub_untitled = state.untitled || state.web;
    menu = menu.submenu(
        tr(lang, "codeTabReopenWith").to_string(),
        window,
        cx,
        move |submenu, _, _| {
            let mut submenu = submenu.min_w(px(200.));
            for mode in CodeOpenWith::ALL {
                // 有未保存修改的文本页签不能重读，否则编辑会被磁盘内容盖掉。
                let available = !sub_checkpoint
                    && !sub_untitled
                    && mode.available(&sub_path, sub_is_text)
                    && !(mode == CodeOpenWith::Text && sub_dirty);
                let target = sub_weak.clone();
                let item_key = sub_key.clone();
                submenu = submenu.item(
                    PopupMenuItem::new(tr(sub_lang, mode.label_key()).to_string())
                        .checked(sub_current == Some(mode))
                        .disabled(!available)
                        .on_click(move |_, window, cx| {
                            let target = target.clone();
                            let item_key = item_key.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.reopen_code_tab(&item_key, mode, window, cx);
                            });
                        }),
                );
            }
            submenu
        },
    );

    // 将文件添加到聊天：只有文本页签有可引用的文本。
    {
        let target = weak.clone();
        let target_key = key.clone();
        menu = menu.item(
            PopupMenuItem::new(tr(lang, "codeAddToChat").to_string())
                .disabled(!state.is_text || state.checkpoint_view || state.untitled || state.web)
                .on_click(move |_, window, cx| {
                    let target = target.clone();
                    let target_key = target_key.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.add_code_tab_to_chat(&target_key, window, cx);
                    });
                }),
        );
    }
    menu = menu.separator();

    // 在文件管理器中显示（系统资源管理器）与在资源管理器中显示（本窗口资源管理器）。
    {
        let target = weak.clone();
        let target_path = path.clone();
        menu = menu.item(
            PopupMenuItem::new(tr(lang, "codeMenuRevealSystem").to_string())
                .disabled(state.checkpoint_view || state.untitled || state.web)
                .on_click(move |_, _, cx| {
                    let target = target.clone();
                    let target_path = target_path.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.reveal_code_path(&target_path);
                        cx.notify();
                    });
                }),
        );
    }
    {
        let target = weak.clone();
        let target_path = path.clone();
        menu = menu.item(
            PopupMenuItem::new(tr(lang, "codeMenuRevealExplorer").to_string())
                // 工作区外的文件不在资源管理器那棵树里（ADR-181），没有可定位的项。
                .disabled(outside || state.checkpoint_view || state.untitled || state.web)
                .on_click(move |_, _, cx| {
                    let target = target.clone();
                    let target_path = target_path.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.reveal_code_tab_in_explorer(&target_path, cx);
                    });
                }),
        );
    }
    menu = menu.separator();

    // 固定 / 取消固定。
    {
        let target = weak;
        let target_key = key;
        let label = tr(
            lang,
            if state.pinned {
                "codeTabUnpin"
            } else {
                "codeTabPin"
            },
        );
        menu = menu.item(
            PopupMenuItem::new(label.to_string()).on_click(move |_, _, cx| {
                let target = target.clone();
                let target_key = target_key.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_code_tab_pin(&target_key, cx);
                });
            }),
        );
    }
    menu
}

impl Shell {
    /// 「将文件添加到聊天」：按源 `composerBlocks.js` 的引用块格式把当前编辑器
    /// 文本追加到任务窗口的输入框。整页编程模式没有任务窗口，写进 `notice` 提
    /// 示；工作台里展开任务面板并回到任务台，让输入框马上能看到。
    pub(crate) fn add_code_tab_to_chat(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.key == key && !code_tab_is_untitled(tab) && !code_tab_is_web(tab))
            .and_then(|tab| match &tab.content {
                CodeTabContent::Text { editor } => {
                    Some((editor.read(cx).value().to_string(), tab.path.clone()))
                }
                _ => None,
            });
        let Some((value, path)) = found else {
            return;
        };
        let current = self.composer_query.read(cx).value().to_string();
        let lines = value.split('\n').count().max(1).min(u32::MAX as usize) as u32;
        let display = path.clone();
        let absolute = self
            .code
            .root
            .clone()
            .map(|root| root.join(&path))
            .unwrap_or_else(|| PathBuf::from(&path));
        let prefix = if current.is_empty() { "" } else { "\n\n" };
        self.append_composer_item(
            ComposerMentionItem::File {
                display,
                path: absolute,
                from: 1,
                to: lines,
            },
            prefix,
            window,
            cx,
        );
        if self.code.open {
            // 源 `addSelectionToChat` 先把智能体列展开，再塞进输入框。
            self.code.ai_open = true;
            self.code.notice = Some(tr(self.lang, "codeTabAddedToChat").to_string());
        } else {
            self.enter_task_workbench();
            self.workbench.console_pane_visible = true;
        }
        cx.notify();
    }

    /// 「重新打开编辑器的方式」：文本编辑器重读磁盘重建页签（脏页签由菜单置灰
    /// 挡住），图片 / 媒体按类型重建媒体预览，系统默认应用交给系统关联程序。
    pub(crate) fn reopen_code_tab(
        &mut self,
        key: &str,
        mode: CodeOpenWith,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.key == key && !code_tab_is_untitled(tab) && !code_tab_is_web(tab))
            .map(|tab| tab.path.clone())
        else {
            return;
        };
        match mode {
            CodeOpenWith::System => {
                self.code.file_error = None;
                let Some(root) = self.code.root.clone() else {
                    return;
                };
                if let Err(error) = code_open_default(&root, &path) {
                    eprintln!(
                        "[code] reopen {path} with system app failed: {}",
                        error.detail
                    );
                    self.code.file_error = Some(error.detail);
                }
            }
            CodeOpenWith::Text => {
                let dirty = self
                    .code
                    .tabs
                    .iter()
                    .find(|tab| tab.key == key)
                    .is_some_and(|tab| match &tab.content {
                        CodeTabContent::Text { editor } => {
                            code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved)
                        }
                        _ => false,
                    });
                if dirty {
                    return;
                }
                self.load_code_tab_as_text(key, window, cx);
            }
            CodeOpenWith::Image | CodeOpenWith::Media => {
                self.load_code_tab_as_media(key, mode, cx);
            }
            CodeOpenWith::Archive => {
                self.load_code_tab_as_archive(key, window, cx);
            }
        }
        self.stop_code_live_preview_if_unused();
        cx.notify();
    }

    fn load_code_tab_as_text(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        let Some(index) = self.code.tabs.iter().position(|tab| tab.key == key) else {
            return;
        };
        let path = self.code.tabs[index].path.clone();
        match code_read(&root, &path) {
            Ok(file) => {
                let size = file.size;
                if file.binary {
                    self.code.tabs[index].saved = String::new();
                    self.code.tabs[index].content = CodeTabContent::Binary;
                    self.code.tabs[index].size = size;
                    self.code.tabs[index].open_mode = CodeOpenMode::Text;
                    self.code.tabs[index].editor_subscription = None;
                    eprintln!("[code] reopen {path} as binary card ({size} bytes)");
                } else {
                    let profile = code_editor_profile(&path, size);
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
                    self.code.tabs[index].saved = file.content;
                    self.code.tabs[index].content = CodeTabContent::Text { editor };
                    self.code.tabs[index].size = size;
                    self.code.tabs[index].open_mode = CodeOpenMode::Text;
                    self.code.tabs[index].editor_subscription = Some(editor_subscription);
                    eprintln!(
                        "[code] reopen {path} as text ({size} bytes, {})",
                        profile.language
                    );
                }
                self.code.live_preview_shared.remove_buffer(&path);
                self.code.active_tab = Some(key.to_string());
                self.code.file_error = None;
                self.code.notice = None;
                self.reveal_active_code_tab();
                self.sync_code_media_for_active_tab(cx);
            }
            Err(error) => {
                eprintln!("[code] reopen {path} as text failed: {}", error.detail);
                self.code.file_error = Some(error.detail);
            }
        }
    }

    fn load_code_tab_as_media(&mut self, key: &str, mode: CodeOpenWith, cx: &mut Context<Self>) {
        let Some(index) = self.code.tabs.iter().position(|tab| tab.key == key) else {
            return;
        };
        let path = self.code.tabs[index].path.clone();
        let kind = match mode {
            CodeOpenWith::Image => Some(CodeMediaKind::Image),
            CodeOpenWith::Media => code_media_kind_for_path(&path),
            _ => None,
        };
        let Some(kind) = kind else {
            return;
        };
        let matches_file = match mode {
            CodeOpenWith::Image => code_media_kind_for_path(&path) == Some(CodeMediaKind::Image),
            CodeOpenWith::Media => matches!(kind, CodeMediaKind::Audio | CodeMediaKind::Video),
            _ => false,
        };
        if !matches_file {
            return;
        }
        let size = self
            .code
            .root
            .clone()
            .and_then(|root| code_stat(&root, &path).ok())
            .map(|stat| stat.size)
            .unwrap_or(0);
        self.code.tabs[index].saved = String::new();
        self.code.tabs[index].content = CodeTabContent::Media(kind);
        self.code.live_preview_shared.remove_buffer(&path);
        self.code.tabs[index].size = size;
        self.code.tabs[index].open_mode = CodeOpenMode::Text;
        self.code.tabs[index].editor_subscription = None;
        self.code.active_tab = Some(key.to_string());
        self.code.file_error = None;
        self.code.notice = None;
        self.reveal_active_code_tab();
        self.sync_code_media_for_active_tab(cx);
        eprintln!("[code] reopen {path} as media ({kind:?}, {size} bytes)");
        cx.notify();
    }

    /// 「归档查看器」：重新读头部并确认字节，确认不了就保留原页签、在编辑区
    /// 顶部说明原因（不把一份其实不是 pak/asar 的文件塞进归档视图）。
    fn load_code_tab_as_archive(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.code.tabs.iter().position(|tab| tab.key == key) else {
            return;
        };
        let path = self.code.tabs[index].path.clone();
        if !code_is_archive_path(&path) {
            return;
        }
        let Some(absolute) = self.code_media_abs_path(&path) else {
            return;
        };
        let size = self
            .code
            .root
            .clone()
            .and_then(|root| code_stat(&root, &path).ok())
            .map(|stat| stat.size)
            .unwrap_or(0);
        match archive_rs::open(&absolute) {
            Ok(Some(listing)) => {
                let view = self.new_code_archive_tab(listing, window, cx);
                self.code.tabs[index].saved = String::new();
                self.code.tabs[index].content = CodeTabContent::Archive(Box::new(view));
                self.code.live_preview_shared.remove_buffer(&path);
                self.code.tabs[index].size = size;
                self.code.tabs[index].open_mode = CodeOpenMode::Text;
                self.code.tabs[index].editor_subscription = None;
                self.code.active_tab = Some(key.to_string());
                self.code.file_error = None;
                self.code.notice = None;
                self.reveal_active_code_tab();
                self.sync_code_media_for_active_tab(cx);
                eprintln!("[code] reopen {path} as archive ({size} bytes)");
            }
            Ok(None) => {
                self.code.file_error = Some(tr(self.lang, "codeArchiveNotRecognized").to_string());
            }
            Err(error) => {
                self.code.file_error = Some(error.to_string());
            }
        }
        cx.notify();
    }

    /// 「在资源管理器中显示」：把侧栏（整页）或停靠面板（工作台）切到资源管理
    /// 器，展开该文件的祖先目录并标成当前项（源 `revealInExplorer` 的
    /// `setView` + `setSideOpen`）。
    pub(crate) fn reveal_code_tab_in_explorer(&mut self, path: &str, cx: &mut Context<Self>) {
        if code_path_is_outside(path) {
            return;
        }
        self.code.view = CodeView::Explorer;
        if self.code.open {
            self.code.side_open = true;
        } else {
            self.workbench.right_panel = Some(WorkbenchPanel::Explorer);
            self.workbench.dock_note = None;
        }
        self.reveal_code_in_explorer(path, cx);
        cx.notify();
    }
}
