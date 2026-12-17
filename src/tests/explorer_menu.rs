//! 资源管理器条目右键菜单的项、顺序与图标（ADR-212）。

use crate::pages::code::explorer::{
    CodeExplorerMenuEntry as Entry, code_explorer_menu_entries,
};
use gpui_kit::assets::IconName;

#[test]
fn file_and_folder_menus_keep_order_and_every_entry_has_an_icon() {
    assert_eq!(
        code_explorer_menu_entries(false),
        vec![
            Entry::Open,
            Entry::AddToComposer,
            Entry::RevealSystem,
            Entry::CopyPath,
            Entry::CopyFullPath,
            Entry::Rename,
            Entry::Delete,
        ]
    );
    assert_eq!(
        code_explorer_menu_entries(true),
        vec![
            Entry::NewFile,
            Entry::NewFolder,
            Entry::RevealSystem,
            Entry::CopyPath,
            Entry::CopyFullPath,
            Entry::Rename,
        ]
    );

    assert_eq!(Entry::NewFile.icon(), IconName::FilePlus);
    assert_eq!(Entry::NewFolder.icon(), IconName::FolderPlus);
    assert_eq!(Entry::Open.icon(), IconName::FileText);
    assert_eq!(Entry::AddToComposer.icon(), IconName::Sparkles);
    assert_eq!(Entry::RevealSystem.icon(), IconName::FolderOpen);
    assert_eq!(Entry::CopyPath.icon(), IconName::Copy);
    assert_eq!(Entry::CopyFullPath.icon(), IconName::Copy);
    assert_eq!(Entry::Rename.icon(), IconName::Pencil);
    assert_eq!(Entry::Delete.icon(), IconName::Trash);

    assert!(Entry::Delete.is_danger());
    assert!(
        code_explorer_menu_entries(true)
            .iter()
            .all(|entry| !entry.is_danger()),
        "目录菜单不提供删除，不能误用危险态"
    );
}

#[test]
fn explorer_menu_items_are_built_through_the_entry_list() {
    let explorer = include_str!("../pages/code/explorer.rs");
    assert!(
        explorer.contains("for entry in code_explorer_menu_entries(is_dir)"),
        "菜单填充必须按纯函数给出的顺序遍历"
    );
    assert!(
        explorer.contains("PopupMenuItem::new(tr(lang, entry.locale_key()).to_string())"),
        "菜单项必须直接从枚举项取文案"
    );
    assert!(
        explorer.contains(".icon(Icon::new(entry.icon()))"),
        "每个菜单项都必须挂上枚举给出的图标"
    );
    assert!(
        explorer.contains("entry_item = entry_item.danger()"),
        "删除项必须保留危险态"
    );
}

#[test]
fn add_to_composer_uses_the_composer_skill_button_icon() {
    let composer = include_str!("../pages/tasks/composer.rs");
    assert!(
        composer.contains(".icon(gpui_kit::assets::IconName::Sparkles)"),
        "输入框技能按钮仍是 Sparkles；如果换了图标，右键菜单的「添加到当前对话框」要跟着换"
    );
}
