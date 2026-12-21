//! 资源管理面板：懒加载文件树、刷新、条目右键菜单（新建文件 / 文件夹、
//! 重命名、删除、复制路径、在系统文件管理器中打开；HTML 文件另有实时预览，
//! ADR-224；文件另有「打开方式…」命令面板，ADR-289）。

use gpui_kit::assets::IconName;

use crate::*;

/// 把一个相对目录与名字拼成新的相对路径（空目录 = 根）。
pub(crate) fn join_code_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

impl Shell {
    pub(crate) fn code_tree_rows_now(&self) -> Vec<(usize, code_rs::CodeEntry)> {
        let root = self
            .code
            .explorer
            .children
            .get("")
            .cloned()
            .unwrap_or_default();
        code_tree_rows(
            &root,
            &self.code.explorer.children,
            &self.code.explorer.expanded,
        )
    }

    pub(crate) fn code_explorer_panel(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let panel_drop_target = weak.clone();
        let menu_weak = weak;
        let drop_highlight = theme.primary.opacity(0.08);
        let header = h_flex()
            .items_center()
            .justify_between()
            .px_2()
            .py_1()
            .flex_shrink_0()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr(lang, "codeViewExplorer")),
            )
            .child(
                Button::new("code-explorer-more")
                    .ghost()
                    .compact()
                    .icon(IconName::Ellipsis)
                    .tooltip(tr(lang, "codeExplorerMore"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let mut menu = menu.min_w(px(180.));
                        let refresh_target = menu_weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(tr(lang, "codeRefresh").to_string())
                                .icon(Icon::new(IconName::RefreshCw))
                                .on_click(move |_, _, cx| {
                                    let target = refresh_target.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.refresh_code_tree(cx);
                                    });
                                }),
                        );
                        let live_target = menu_weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(tr(lang, "codeLivePreview").to_string())
                                .icon(Icon::new(IconName::Globe))
                                .on_click(move |_, window, cx| {
                                    let target = live_target.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.start_code_live_preview(window, cx);
                                    });
                                }),
                        );
                        menu
                    }),
            );
        let rows = self.code_tree_rows_now();
        let body = if rows.is_empty() {
            v_flex().p_2().child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeExplorerEmpty")),
            )
        } else {
            let mut list = v_flex().p_1().gap(px(1.)).w_full();
            for (depth, entry) in rows {
                list = list.child(self.code_explorer_row(cx, theme, depth, entry));
            }
            list
        };
        let mut panel = v_flex().size_full().min_h(px(0.)).child(header);
        if let Some(error) = &self.code.explorer.error {
            panel = panel.child(
                div()
                    .px_2()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }
        panel
            .child(
                div()
                    .id("code-explorer-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(body),
            )
            // 拖到面板空白处 = 复制到工作区根目录（ADR-182）；文件夹行上的落点
            // 会先接管并停止冒泡。
            .on_drop::<ExternalPaths>(move |paths, _, cx| {
                let target = panel_drop_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.drop_code_files_into("", paths, cx);
                });
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_highlight))
            .into_any_element()
    }

    fn code_explorer_row(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        depth: usize,
        entry: code_rs::CodeEntry,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let expanded = entry.is_dir && self.code.explorer.expanded.contains(&entry.path);
        let active = self.code.explorer.active.as_deref() == Some(entry.path.as_str());
        // Material Icon Theme（ADR-132）：文件与文件夹各自按名字选 SVG，颜色写在
        // SVG 里，所以不挂 `text_color`；尺寸照原网页的 15px。
        let icon_id = if entry.is_dir {
            crate::assets::material_icons::folder_icon_id(&entry.name, expanded)
        } else {
            crate::assets::material_icons::file_icon_id(&entry.name)
        };
        let click_target = weak.clone();
        let click_path = entry.path.clone();
        let is_dir = entry.is_dir;
        let menu_weak = weak.clone();
        let menu_lang = self.lang;
        let menu_path = entry.path.clone();
        let menu_root = self.code.root_path.clone();
        let menu_is_dir = entry.is_dir;
        let menu_can_open_with = !entry.is_dir && code_explorer_can_open_with(&entry.path);
        let drop_target = weak.clone();
        let drop_path = entry.path.clone();
        let drop_highlight = theme.primary.opacity(0.08);
        h_flex()
            .id(SharedString::from(format!("code-explorer-{}", entry.path)))
            .items_center()
            .gap_1()
            .w_full()
            .pl(px(8. + depth as f32 * 12.))
            .pr_1()
            .py(px(3.))
            .rounded_md()
            .when(active, |el| el.bg(theme.accent))
            .child(
                // 走 `img` 而不是 `Icon`/`svg()`：GPUI 的 `svg()` 把整张图涂成单一字色，
                // Material 图标的多色填充（Python 蓝黄、Rust 橙、文件夹灰）会全黑。
                gpui_kit::img(crate::assets::material_icons::icon_path(icon_id))
                    .size(px(15.))
                    .into_any_element(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(entry.name.clone()),
            )
            .click(theme, move |_, window, app| {
                let target = click_target.clone();
                let path = click_path.clone();
                let _ = target.update(app, |this, cx| {
                    if is_dir {
                        this.toggle_code_folder(&path, cx);
                    } else {
                        this.open_code_file(&path, window, cx);
                        cx.notify();
                    }
                });
            })
            .when(is_dir, move |el| {
                let target = drop_target.clone();
                let path = drop_path.clone();
                el.on_drop::<ExternalPaths>(move |paths, _, cx| {
                    let target = target.clone();
                    let path = path.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.drop_code_files_into(&path, paths, cx);
                        cx.stop_propagation();
                    });
                })
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_highlight))
            })
            .context_menu(move |menu, _, _| {
                fill_code_explorer_menu(
                    menu,
                    menu_weak.clone(),
                    menu_lang,
                    menu_is_dir,
                    menu_can_open_with,
                    &menu_path,
                    &menu_root,
                )
            })
    }

    /// 从系统资源管理器把文件拖到资源管理器的某个文件夹上（ADR-182）：复制
    /// 到该目录，目录行 / 根目录空白处都是落点。目录跳过（与编辑区拖入一致）；
    /// 同名已存在不覆盖，交给 `copy_files_into` 报 409 并把原因写到面板顶部。
    pub(crate) fn drop_code_files_into(
        &mut self,
        dir: &str,
        paths: &ExternalPaths,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        let files: Vec<PathBuf> = paths
            .paths()
            .iter()
            .filter(|dropped| !dropped.is_dir())
            .map(|dropped| dropped.to_path_buf())
            .collect();
        if files.is_empty() {
            return;
        }
        match code_rs::copy_files_into(&root, dir, &files) {
            Ok(result) => {
                eprintln!(
                    "[code] dropped {} file(s) into {}",
                    result.copied.len(),
                    if result.dir.is_empty() {
                        "."
                    } else {
                        result.dir.as_str()
                    }
                );
                self.code.explorer.error = None;
                if !dir.is_empty() {
                    self.code.explorer.expanded.insert(dir.to_string());
                }
                self.reload_code_folder(dir, cx);
            }
            Err(error) => {
                eprintln!("[code] drop copy into {dir} failed: {}", error.detail);
                self.code.explorer.error = Some(error.detail);
                cx.notify();
            }
        }
    }

    pub(crate) fn refresh_code_tree(&mut self, cx: &mut Context<Self>) {
        eprintln!("[code] refresh tree root={}", self.code.root_path);
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match code_rs::read_tree(&root, "") {
            Ok(listing) => {
                self.code
                    .explorer
                    .children
                    .insert(String::new(), listing.entries);
                self.code.explorer.error = None;
            }
            Err(error) => {
                self.code.explorer.error = Some(error.detail);
            }
        }
        let dirs: Vec<String> = self.code.explorer.expanded.iter().cloned().collect();
        let mut stale = Vec::new();
        for dir in dirs {
            match code_rs::read_tree(&root, &dir) {
                Ok(listing) => {
                    self.code.explorer.children.insert(dir, listing.entries);
                }
                Err(_) => stale.push(dir),
            }
        }
        for dir in stale {
            self.code.explorer.expanded.remove(&dir);
            self.code.explorer.children.remove(&dir);
        }
        cx.notify();
    }

    pub(crate) fn toggle_code_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.code.explorer.expanded.contains(path) {
            self.code.explorer.expanded.remove(path);
        } else {
            self.code.explorer.expanded.insert(path.to_string());
            self.reload_code_folder(path, cx);
            self.code.explorer.active = Some(path.to_string());
        }
        cx.notify();
    }

    pub(crate) fn reload_code_folder(&mut self, dir: &str, cx: &mut Context<Self>) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match code_rs::read_tree(&root, dir) {
            Ok(listing) => {
                self.code
                    .explorer
                    .children
                    .insert(dir.to_string(), listing.entries);
                self.code.explorer.error = None;
            }
            Err(error) => {
                self.code.explorer.error = Some(error.detail);
            }
        }
        cx.notify();
    }

    fn reload_code_parent(&mut self, path: &str, cx: &mut Context<Self>) {
        let parent = path.rsplit_once('/').map(|(head, _)| head).unwrap_or("");
        self.reload_code_folder(parent, cx);
        self.code.explorer.active = Some(path.to_string());
    }

    /// 打开搜索 / 版本控制里的文件时把它的祖先目录都展开并补齐列表，让资源
    /// 管理器能看到当前文件（源里 `CodeModePage` 的定位逻辑同一件事）。
    pub(crate) fn reveal_code_in_explorer(&mut self, path: &str, cx: &mut Context<Self>) {
        // 工作区外的绝对路径不在资源管理器这棵树里（ADR-181）：没有可展开的祖先。
        if code_path_is_outside(path) {
            return;
        }
        for folder in code_ancestor_folders(path) {
            self.code.explorer.expanded.insert(folder.clone());
            if !self.code.explorer.children.contains_key(&folder) {
                self.reload_code_folder(&folder, cx);
            }
        }
    }

    pub(crate) fn reveal_code_path(&mut self, path: &str) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        if let Err(error) = code_reveal(&root, path) {
            eprintln!("[code] reveal {path} failed: {}", error.detail);
            self.code.notice = Some(tr(self.lang, "codeRevealFailed").to_string());
        }
    }

    /// 资源管理器输入层的提交：按 `CodePrompt` 发出创建 / 重命名请求。
    pub(crate) fn submit_code_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.code.prompt.clone() else {
            return;
        };
        let Some(input) = self.code.prompt_input.clone() else {
            return;
        };
        let name = input.read(cx).value().trim().to_string();
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            self.code.prompt_error = Some(tr(self.lang, "codeCreateFailed").to_string());
            cx.notify();
            return;
        }
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match prompt {
            CodePrompt::NewFile { parent } => {
                let path = join_code_path(&parent, &name);
                match code_rs::create_entry(&root, &path, false) {
                    Ok(created) => {
                        self.finish_code_prompt();
                        self.reload_code_parent(&created.path, cx);
                    }
                    Err(error) => {
                        self.code.prompt_error = Some(error.detail);
                    }
                }
            }
            CodePrompt::NewFolder { parent } => {
                let path = join_code_path(&parent, &name);
                match code_rs::create_entry(&root, &path, true) {
                    Ok(created) => {
                        self.finish_code_prompt();
                        self.reload_code_folder(&parent, cx);
                        self.code.explorer.expanded.insert(created.path.clone());
                        self.reload_code_folder(&created.path, cx);
                    }
                    Err(error) => {
                        self.code.prompt_error = Some(error.detail);
                    }
                }
            }
            CodePrompt::Rename { path } => match code_rs::rename_entry(&root, &path, &name) {
                Ok(renamed) => {
                    self.finish_code_prompt();
                    self.rename_code_tab(&path, &renamed.path);
                    let parent = renamed
                        .path
                        .rsplit_once('/')
                        .map(|(head, _)| head)
                        .unwrap_or("")
                        .to_string();
                    self.reload_code_folder(&parent, cx);
                    self.code.explorer.active = Some(renamed.path);
                }
                Err(error) => {
                    self.code.prompt_error = Some(error.detail);
                }
            },
        }
        cx.notify();
    }

    fn finish_code_prompt(&mut self) {
        self.code.prompt = None;
        self.code.prompt_error = None;
    }

    pub(crate) fn confirm_code_delete(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.code.delete_pending.take() else {
            return;
        };
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match code_rs::delete_file(&root, &path) {
            Ok(()) => {
                self.close_code_tab_path(&path, cx);
                self.reload_code_parent(&path, cx);
                self.code.notice = None;
            }
            Err(error) => {
                self.code.notice = Some(error.detail);
            }
        }
        cx.notify();
    }
}

/// 资源管理条目右键菜单的项与顺序（ADR-212）：文件与目录各一套，图标、文案键和
/// 危险态集中在枚举上，菜单填充按枚举顺序逐项构造，新增项不会漏画图标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeExplorerMenuEntry {
    NewFile,
    NewFolder,
    Open,
    OpenWith,
    LivePreview,
    AddToComposer,
    RevealSystem,
    CopyPath,
    CopyFullPath,
    Rename,
    Delete,
}

impl CodeExplorerMenuEntry {
    pub(crate) fn locale_key(self) -> &'static str {
        match self {
            Self::NewFile => "codeMenuNewFile",
            Self::NewFolder => "codeMenuNewFolder",
            Self::Open => "codeMenuOpen",
            Self::OpenWith => "codeMenuOpenWith",
            Self::LivePreview => "codeLivePreview",
            Self::AddToComposer => "codeMenuAddToComposer",
            Self::RevealSystem => "codeMenuRevealSystem",
            Self::CopyPath => "codeMenuCopyPath",
            Self::CopyFullPath => "codeMenuCopyFullPath",
            Self::Rename => "codeMenuRename",
            Self::Delete => "modelDelete",
        }
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            Self::NewFile => IconName::FilePlus,
            Self::NewFolder => IconName::FolderPlus,
            Self::Open => IconName::FileText,
            Self::OpenWith => IconName::FilePen,
            Self::LivePreview => IconName::Globe,
            Self::AddToComposer => IconName::Sparkles,
            Self::RevealSystem => IconName::FolderOpen,
            Self::CopyPath | Self::CopyFullPath => IconName::Copy,
            Self::Rename => IconName::Pencil,
            Self::Delete => IconName::Trash,
        }
    }

    pub(crate) fn is_danger(self) -> bool {
        matches!(self, Self::Delete)
    }
}

/// 文件是否适合显示「打开方式…」：图片 / 音视频有自己的查看器，`.pak` /
/// `.asar` 有自己的归档列表，都不走文本编辑器的读法选择（ADR-289）。
pub(crate) fn code_explorer_can_open_with(path: &str) -> bool {
    code_media_kind_for_path(path).is_none() && !code_is_archive_path(path)
}

/// 条目右键菜单的项：目录给新建与共用项；文件给打开 / 添加到对话与共用项，
/// 文本类文件在「打开」之后多一项「打开方式…」（ADR-289），HTML 文件在
/// 「打开方式…」之后多一项「实时预览」（ADR-224）。
pub(crate) fn code_explorer_menu_entries(
    is_dir: bool,
    is_html: bool,
    can_open_with: bool,
) -> Vec<CodeExplorerMenuEntry> {
    if is_dir {
        vec![
            CodeExplorerMenuEntry::NewFile,
            CodeExplorerMenuEntry::NewFolder,
            CodeExplorerMenuEntry::RevealSystem,
            CodeExplorerMenuEntry::CopyPath,
            CodeExplorerMenuEntry::CopyFullPath,
            CodeExplorerMenuEntry::Rename,
        ]
    } else {
        let mut entries = vec![CodeExplorerMenuEntry::Open];
        if can_open_with {
            entries.push(CodeExplorerMenuEntry::OpenWith);
        }
        if is_html {
            entries.push(CodeExplorerMenuEntry::LivePreview);
        }
        entries.extend([
            CodeExplorerMenuEntry::AddToComposer,
            CodeExplorerMenuEntry::RevealSystem,
            CodeExplorerMenuEntry::CopyPath,
            CodeExplorerMenuEntry::CopyFullPath,
            CodeExplorerMenuEntry::Rename,
            CodeExplorerMenuEntry::Delete,
        ]);
        entries
    }
}

/// 资源管理条目的右键菜单（展开时重建全部项）。
fn fill_code_explorer_menu(
    menu: PopupMenu,
    weak: WeakEntity<Shell>,
    lang: Lang,
    is_dir: bool,
    can_open_with: bool,
    path: &str,
    root_text: &str,
) -> PopupMenu {
    let mut menu = menu.min_w(px(180.));
    let is_html = !is_dir && code_preview_kind_for_path(path) == Some(CodePreviewKind::Html);
    for entry in code_explorer_menu_entries(is_dir, is_html, can_open_with) {
        let target = weak.clone();
        let target_path = path.to_string();
        let target_root = root_text.to_string();
        let mut entry_item = PopupMenuItem::new(tr(lang, entry.locale_key()).to_string())
            .icon(Icon::new(entry.icon()));
        if entry.is_danger() {
            entry_item = entry_item.danger();
        }
        let item = entry_item.on_click(move |_, window, cx| {
            let target = target.clone();
            let target_path = target_path.clone();
            let target_root = target_root.clone();
            // 等右键菜单先收掉、把焦点还回原处，再开命令面板；否则 Dialog 会把
            // 即将消失的菜单焦点记成关闭后的归还目标（ADR-289）。
            if entry == CodeExplorerMenuEntry::OpenWith {
                window.defer(cx, move |window, cx| {
                    let _ = target.update(cx, |this, cx| {
                        this.open_code_open_with_palette(&target_path, window, cx);
                    });
                });
                return;
            }
            let _ = target.update(cx, |this, cx| {
                match entry {
                    CodeExplorerMenuEntry::NewFile => {
                        this.open_code_prompt(
                            CodePrompt::NewFile {
                                parent: target_path,
                            },
                            window,
                            cx,
                        );
                    }
                    CodeExplorerMenuEntry::NewFolder => {
                        this.open_code_prompt(
                            CodePrompt::NewFolder {
                                parent: target_path,
                            },
                            window,
                            cx,
                        );
                    }
                    CodeExplorerMenuEntry::Open => {
                        this.open_code_file(&target_path, window, cx);
                    }
                    CodeExplorerMenuEntry::OpenWith => {}
                    CodeExplorerMenuEntry::LivePreview => {
                        this.start_code_live_preview_file(&target_path, window, cx);
                    }
                    // 与 `@` 选中整文件同一枚 chip，只是入口不同（ADR-196）。
                    CodeExplorerMenuEntry::AddToComposer => {
                        this.add_code_file_to_composer(&target_path, window, cx);
                    }
                    CodeExplorerMenuEntry::RevealSystem => {
                        this.reveal_code_path(&target_path);
                    }
                    CodeExplorerMenuEntry::CopyPath => {
                        cx.write_to_clipboard(ClipboardItem::new_string(target_path));
                    }
                    CodeExplorerMenuEntry::CopyFullPath => {
                        let full = absolute_code_path(&target_root, &target_path);
                        cx.write_to_clipboard(ClipboardItem::new_string(full));
                    }
                    CodeExplorerMenuEntry::Rename => {
                        this.open_code_prompt(CodePrompt::Rename { path: target_path }, window, cx);
                    }
                    CodeExplorerMenuEntry::Delete => {
                        this.code.delete_pending = Some(target_path);
                    }
                }
                cx.notify();
            });
        });
        menu = menu.item(item);
    }
    menu
}
