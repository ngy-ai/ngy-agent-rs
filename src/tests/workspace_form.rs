//! 新建工作空间的自动填名：路径末段怎么取、什么时候覆盖用户写的名字（ADR-169）。

use crate::forms::workspace::{workspace_auto_name, workspace_name_from_root};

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
    assert_eq!(workspace_name_from_root(r"\\server\share\\"), Some("share".to_string()));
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
