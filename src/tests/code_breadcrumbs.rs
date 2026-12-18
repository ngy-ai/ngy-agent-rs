//! 编辑区面包屑行的纯逻辑：路径怎么分段、工作区外文件为什么没有资源管理器
//! 目标、右端语言模式怎么写，以及它确实挂在页签条下面（ADR-192）。

use crate::pages::code::breadcrumbs::{
    CodeBreadcrumbKind, code_breadcrumbs, code_language_display,
};

#[test]
fn workspace_paths_become_root_folders_and_file() {
    let crumbs = code_breadcrumbs("ngy-rust-agent", "src/pages/code/editor.rs");
    let labels: Vec<&str> = crumbs.iter().map(|crumb| crumb.label.as_str()).collect();
    assert_eq!(
        labels,
        ["ngy-rust-agent", "src", "pages", "code", "editor.rs"]
    );
    assert_eq!(crumbs[0].target.as_deref(), Some(""));
    assert_eq!(crumbs[1].target.as_deref(), Some("src"));
    assert_eq!(crumbs[3].target.as_deref(), Some("src/pages/code"));
    assert_eq!(
        crumbs[4].target.as_deref(),
        Some("src/pages/code/editor.rs")
    );
    assert_eq!(crumbs[4].kind, CodeBreadcrumbKind::File);
    assert!(
        crumbs[..4]
            .iter()
            .all(|crumb| crumb.kind == CodeBreadcrumbKind::Folder)
    );
}

#[test]
fn outside_paths_keep_their_absolute_shape_without_explorer_targets() {
    let crumbs = code_breadcrumbs("workspace", "E:/projects/other/README.md");
    let labels: Vec<&str> = crumbs.iter().map(|crumb| crumb.label.as_str()).collect();
    assert_eq!(labels, ["E:", "projects", "other", "README.md"]);
    assert!(
        crumbs.iter().all(|crumb| crumb.target.is_none()),
        "工作区外的路径不在资源管理器里，不能给出一个点了没反应的目标（ADR-181）"
    );
    assert_eq!(crumbs[3].kind, CodeBreadcrumbKind::File);
}

#[test]
fn backslashes_root_files_and_empty_paths_are_stable() {
    let crumbs = code_breadcrumbs("ws", "src\\main.rs");
    let labels: Vec<&str> = crumbs.iter().map(|crumb| crumb.label.as_str()).collect();
    assert_eq!(labels, ["ws", "src", "main.rs"]);
    assert_eq!(crumbs[2].target.as_deref(), Some("src/main.rs"));

    let root_file = code_breadcrumbs("ws", "README.md");
    assert_eq!(root_file.len(), 2);
    assert_eq!(root_file[1].target.as_deref(), Some("README.md"));
    assert_eq!(root_file[1].kind, CodeBreadcrumbKind::File);

    let empty = code_breadcrumbs("ws", "");
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].label, "ws");
    assert_eq!(empty[0].target.as_deref(), Some(""));
}

#[test]
fn language_mode_labels_cover_the_editor_vocabulary() {
    assert_eq!(code_language_display("rust"), Some("Rust"));
    assert_eq!(code_language_display("markdown"), Some("Markdown"));
    assert_eq!(code_language_display("typescript"), Some("TypeScript"));
    assert_eq!(code_language_display("python"), Some("Python"));
    assert_eq!(code_language_display("plaintext"), None);
    assert_eq!(code_language_display("some-new-language"), None);
}

#[test]
fn the_breadcrumb_row_is_built_under_the_tab_strip() {
    let editor = include_str!("../pages/code/editor.rs");
    let tabs = editor
        .find("self.code_editor_tabs(cx, theme)")
        .expect("页签条必须先挂到编辑区");
    let breadcrumbs = editor
        .find("self.code_breadcrumbs_bar(cx, theme, tab)")
        .expect("页签条下面要有面包屑行（ADR-192）");
    assert!(
        breadcrumbs > tabs,
        "面包屑必须在页签条之后、编辑器正文之前挂上"
    );
    let tab_bar = include_str!("../pages/code/editor_tabs.rs");
    assert!(
        tab_bar.contains("TabBar::new(\"code-tabs-strip\")"),
        "编辑区页签条由 editor_tabs 画出"
    );
    let source = include_str!("../pages/code/breadcrumbs.rs");
    assert!(
        source.contains(".click(theme"),
        "可点的路径段要经过 ClickTo::click（ADR-050）"
    );
}
