//! 资源管理器条目右键菜单的项、顺序与图标（ADR-212 / ADR-224 / ADR-289）。

use crate::pages::code::explorer::{
    CodeExplorerMenuEntry as Entry, code_explorer_can_open_with, code_explorer_menu_entries,
};
use crate::pages::code::model::{CodePreviewKind, code_preview_kind_for_path};
use gpui_kit::assets::IconName;

#[test]
fn file_and_folder_menus_keep_order_and_every_entry_has_an_icon() {
    assert_eq!(
        code_explorer_menu_entries(false, false, true),
        vec![
            Entry::Open,
            Entry::OpenWith,
            Entry::AddToComposer,
            Entry::RevealSystem,
            Entry::CopyPath,
            Entry::CopyFullPath,
            Entry::Rename,
            Entry::Delete,
        ]
    );
    assert_eq!(
        code_explorer_menu_entries(false, true, true),
        vec![
            Entry::Open,
            Entry::OpenWith,
            Entry::LivePreview,
            Entry::AddToComposer,
            Entry::RevealSystem,
            Entry::CopyPath,
            Entry::CopyFullPath,
            Entry::Rename,
            Entry::Delete,
        ],
        "HTML 文件在「打开」之后有「打开方式…」，再接「实时预览」"
    );
    assert_eq!(
        code_explorer_menu_entries(false, false, false),
        vec![
            Entry::Open,
            Entry::AddToComposer,
            Entry::RevealSystem,
            Entry::CopyPath,
            Entry::CopyFullPath,
            Entry::Rename,
            Entry::Delete,
        ],
        "图片 / 音视频 / 归档文件不走文本编辑器的打开方式选择"
    );
    assert_eq!(
        code_explorer_menu_entries(true, false, false),
        vec![
            Entry::NewFile,
            Entry::NewFolder,
            Entry::RevealSystem,
            Entry::CopyPath,
            Entry::CopyFullPath,
            Entry::Rename,
        ]
    );
    assert_eq!(
        code_explorer_menu_entries(true, true, true),
        code_explorer_menu_entries(true, false, false),
        "目录菜单不受 HTML 与打开方式标记影响"
    );

    assert_eq!(Entry::NewFile.icon(), IconName::FilePlus);
    assert_eq!(Entry::NewFolder.icon(), IconName::FolderPlus);
    assert_eq!(Entry::Open.icon(), IconName::FileText);
    assert_eq!(Entry::OpenWith.icon(), IconName::FilePen);
    assert_eq!(Entry::LivePreview.icon(), IconName::Globe);
    assert_eq!(Entry::AddToComposer.icon(), IconName::Sparkles);
    assert_eq!(Entry::RevealSystem.icon(), IconName::FolderOpen);
    assert_eq!(Entry::CopyPath.icon(), IconName::Copy);
    assert_eq!(Entry::CopyFullPath.icon(), IconName::Copy);
    assert_eq!(Entry::Rename.icon(), IconName::Pencil);
    assert_eq!(Entry::Delete.icon(), IconName::Trash);
    assert_eq!(Entry::OpenWith.locale_key(), "codeMenuOpenWith");
    assert_eq!(Entry::LivePreview.locale_key(), "codeLivePreview");

    assert!(Entry::Delete.is_danger());
    assert!(!Entry::OpenWith.is_danger());
    assert!(!Entry::LivePreview.is_danger());
    assert!(
        code_explorer_menu_entries(true, false, false)
            .iter()
            .all(|entry| !entry.is_danger()),
        "目录菜单不提供删除，不能误用危险态"
    );
}

#[test]
fn html_files_get_live_preview_in_their_context_menu() {
    for path in ["index.html", "web-admin/index.htm", "docs/page.HTM"] {
        let is_html = code_preview_kind_for_path(path) == Some(CodePreviewKind::Html);
        assert!(is_html, "{path} 应按 HTML 文档处理");
        assert!(
            code_explorer_menu_entries(false, is_html, code_explorer_can_open_with(path))
                .contains(&Entry::LivePreview),
            "{path} 的右键菜单要有实时预览"
        );
    }
    for path in ["src/main.rs", "README.md", "image.png", "notes.txt"] {
        let is_html = code_preview_kind_for_path(path) == Some(CodePreviewKind::Html);
        assert!(!is_html, "{path} 不是 HTML 文档");
        assert!(
            !code_explorer_menu_entries(false, is_html, code_explorer_can_open_with(path))
                .contains(&Entry::LivePreview),
            "{path} 的右键菜单不应出现实时预览"
        );
    }
}

#[test]
fn open_with_is_offered_for_text_files_but_not_media_or_archives() {
    for path in [
        "src/main.rs",
        "docs/page.html",
        "README.md",
        "assets/icon.svg",
        "notes.txt",
    ] {
        assert!(code_explorer_can_open_with(path), "{path} 应提供打开方式");
        assert!(
            code_explorer_menu_entries(false, false, code_explorer_can_open_with(path))
                .contains(&Entry::OpenWith),
            "{path} 的右键菜单要有「打开方式…」"
        );
    }
    for path in [
        "image.png",
        "clip.mp4",
        "song.mp3",
        "bundle.pak",
        "app.asar",
    ] {
        assert!(
            !code_explorer_can_open_with(path),
            "{path} 不应提供打开方式"
        );
        assert!(
            !code_explorer_menu_entries(false, false, code_explorer_can_open_with(path))
                .contains(&Entry::OpenWith),
            "{path} 的右键菜单不应出现「打开方式…」"
        );
    }
}

#[test]
fn explorer_menu_items_are_built_through_the_entry_list() {
    let menu_source = include_str!("../pages/code/explorer_menu.rs");
    assert!(
        menu_source
            .contains("for entry in code_explorer_menu_entries(is_dir, is_html, can_open_with)"),
        "菜单填充必须按纯函数给出的顺序遍历"
    );
    assert!(
        menu_source.contains(
            "let is_html = !is_dir && code_preview_kind_for_path(path) == Some(CodePreviewKind::Html);"
        ),
        "HTML 判断必须从路径走统一的文档预览分类"
    );
    assert!(
        menu_source.contains("PopupMenuItem::new(tr(lang, entry.locale_key()).to_string())"),
        "菜单项必须直接从枚举项取文案"
    );
    assert!(
        menu_source.contains(".icon(Icon::new(entry.icon()))"),
        "每个菜单项都必须挂上枚举给出的图标"
    );
    assert!(
        menu_source.contains("entry_item = entry_item.danger()"),
        "删除项必须保留危险态"
    );
    assert!(
        menu_source.contains("this.start_code_live_preview_file(&target_path, window, cx)"),
        "「实时预览」菜单项必须打开被点的那个文件，而不是复用「⋯」菜单的入口挑选"
    );
    let explorer = include_str!("../pages/code/explorer.rs");
    assert!(
        explorer.contains(
            "let menu_can_open_with = !entry.is_dir && code_explorer_can_open_with(&entry.path);"
        ),
        "行菜单的「打开方式…」开关必须走统一的文件类型判断"
    );
    assert!(
        menu_source.contains("this.open_code_open_with_palette(&target_path, window, cx)"),
        "「打开方式…」必须打开命令面板并传入被点的文件"
    );
    assert!(
        menu_source.contains("window.defer(cx, move |window, cx|"),
        "命令面板要等右键菜单收掉后再开，焦点才能还给原处"
    );
}

#[test]
fn add_to_composer_uses_the_composer_skill_button_icon() {
    let composer = include_str!("../pages/tasks/composer_pickers.rs");
    assert!(
        composer.contains(".icon(gpui_kit::assets::IconName::Sparkles)"),
        "输入框技能按钮仍是 Sparkles；如果换了图标，右键菜单的「添加到当前对话框」要跟着换"
    );
}
