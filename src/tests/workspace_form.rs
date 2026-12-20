//! 新建工作空间的自动填名：路径末段怎么取、什么时候覆盖用户写的名字（ADR-169）。
//! 外加「选择文件夹」必须是主窗口的模态对话框（ADR-173）。

use crate::forms::workspace::{workspace_auto_name, workspace_name_from_root};

/// 原生 `IFileOpenDialog::Show(None)` 开出来的是无主窗口的对话框：能丢到主窗口
/// 后面、关掉之前还能点回主窗口。单测里弹不出真对话框，所以钉住源码形状：
/// `Show` 必须收到 owner，两个入口也必须把窗口句柄交出去。改回无主窗口就会红。
#[test]
fn native_pickers_open_with_an_owner() {
    let dialogs = include_str!("../dialogs.rs");
    assert!(
        !dialogs.contains("dialog.Show(None)"),
        "dialogs.rs opened the picker without an owner — it is not modal"
    );
    assert!(
        dialogs.contains("dialog.Show(owner)"),
        "dialogs.rs must pass the owner HWND to IFileOpenDialog::Show"
    );

    let workspace = include_str!("../forms/workspace.rs");
    assert!(
        workspace.contains("owner_hwnd(window)") && workspace.contains("pick_folder(owner)"),
        "the workspace folder button must hand the owner HWND to the picker"
    );

    let skills = include_str!("../pages/skills_add.rs");
    assert!(
        !skills.contains("pick_folder()") && !skills.contains("pick_zip()"),
        "the skill page uses the same picker and must pass an owner too"
    );
}

#[test]
fn folder_name_accepts_both_slashes_and_trailing_separators() {
    assert_eq!(
        workspace_name_from_root(r"E:\projects\just-study"),
        Some("just-study".to_string())
    );
    assert_eq!(
        workspace_name_from_root(r"E:\projects\just-study\\"),
        Some("just-study".to_string())
    );
    assert_eq!(
        workspace_name_from_root("E:/projects/my project/"),
        Some("my project".to_string())
    );
    assert_eq!(
        workspace_name_from_root(r"\\server\share\agent"),
        Some("agent".to_string())
    );
    assert_eq!(
        workspace_name_from_root("  E:/a/b  "),
        Some("b".to_string())
    );
}

#[test]
fn a_root_without_a_folder_name_changes_nothing() {
    assert_eq!(workspace_name_from_root(""), None);
    assert_eq!(workspace_name_from_root("   "), None);
    assert_eq!(workspace_name_from_root(r"E:\"), None);
    assert_eq!(
        workspace_name_from_root(r"\\server\share\\"),
        Some("share".to_string())
    );
}

#[test]
fn an_empty_or_auto_filled_name_follows_the_path() {
    assert_eq!(
        workspace_auto_name(r"E:\projects\just-study", "", None),
        Some("just-study".to_string())
    );
    assert_eq!(
        workspace_auto_name(r"E:/projects/next", "just-study", Some("just-study")),
        Some("next".to_string())
    );
    assert_eq!(
        workspace_auto_name(r"E:\projects\next", "  ", None),
        Some("next".to_string())
    );
}

#[test]
fn a_name_the_user_wrote_is_kept() {
    assert_eq!(
        workspace_auto_name(r"E:\projects\just-study", "我的工作区", Some("projects")),
        None
    );
    assert_eq!(
        workspace_auto_name(r"E:\projects\just-study", "my project", None),
        None
    );
    assert_eq!(workspace_auto_name(r"E:\", "", None), None);
}
