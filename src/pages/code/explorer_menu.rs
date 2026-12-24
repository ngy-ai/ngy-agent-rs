//! 资源管理器条目右键菜单的项、顺序、图标与填充（从 `explorer.rs` 拆出，
//! 守住单文件行数上限）。文件与目录各一套菜单，图标、文案键与危险态集中在
//! 枚举上，菜单填充按枚举顺序逐项构造（ADR-212 / ADR-224 / ADR-289）。

use gpui_kit::assets::IconName;

use crate::*;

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
pub(crate) fn fill_code_explorer_menu(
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
