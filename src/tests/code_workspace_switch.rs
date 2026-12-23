//! 切换工作台工作区时编辑区不关闭（ADR-185）：旧页签转成绝对路径后跟着
//! `CodeMode` 搬过去，保存仍写回原文件。

use crate::*;

fn function_body<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing {signature}"));
    let rest = &source[start..];
    match rest.find("\n    }\n") {
        Some(end) => &rest[..end],
        None => rest,
    }
}

#[test]
fn a_tab_from_the_old_workspace_becomes_an_absolute_path() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let expected = code_rs::absolute_code_path(&root.join("src/main.rs")).unwrap();
    assert_eq!(
        code_tab_path_after_workspace_change(root, "src/main.rs"),
        expected
    );

    // 已经是工作区外页签（绝对路径）的保持不变，重复转不会叠出一层。
    assert_eq!(
        code_tab_path_after_workspace_change(root, &expected),
        expected
    );
}

#[test]
fn tab_lookup_matches_a_rebased_tab_through_its_absolute_path() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let absolute = code_rs::absolute_code_path(&root.join("src/main.rs")).unwrap();
    assert!(code_tab_matches_path(root, "src/main.rs", &absolute));
    assert!(code_tab_matches_path(root, &absolute, "src/main.rs"));
    assert!(!code_tab_matches_path(root, &absolute, "src/lib.rs"));
    assert!(!code_tab_matches_path(root, "src/main.rs", "src/lib.rs"));
}

#[test]
fn retargeting_keeps_tabs_active_path_and_open_mode() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let expected = code_rs::absolute_code_path(&root.join("assets/logo.png")).unwrap();
    let mut code = CodeMode::default();
    code.tabs.push(CodeTab {
        key: "assets/logo.png".to_string(),
        path: "assets/logo.png".to_string(),
        saved: String::new(),
        content: CodeTabContent::Media(CodeMediaKind::Image),
        size: 0,
        pinned: false,
        open_mode: CodeOpenMode::Text,
        editor_subscription: None,
        read_only: false,
        checkpoint_view: false,
    });
    code.active_tab = Some("assets/logo.png".to_string());

    code.retarget_tab_paths(root);

    assert_eq!(code.tabs.len(), 1, "换根不能丢掉页签");
    assert_eq!(code.tabs[0].path, expected);
    assert_eq!(code.tabs[0].open_mode, CodeOpenMode::Text);
    assert_eq!(code.active_tab.as_deref(), Some(expected.as_str()));
}

#[test]
fn retargeting_keeps_checkpoint_tab_keys_while_moving_the_real_path() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let expected = code_rs::absolute_code_path(&root.join("src/main.rs")).unwrap();
    let mut code = CodeMode::default();
    code.tabs.push(CodeTab {
        key: "diff:task-1:src/main.rs".to_string(),
        path: "src/main.rs".to_string(),
        saved: String::new(),
        content: CodeTabContent::Media(CodeMediaKind::Image),
        size: 0,
        pinned: false,
        open_mode: CodeOpenMode::Text,
        editor_subscription: None,
        read_only: false,
        checkpoint_view: true,
    });
    code.active_tab = Some("diff:task-1:src/main.rs".to_string());

    code.retarget_tab_paths(root);

    assert_eq!(code.tabs[0].path, expected, "真实路径跟着换根");
    assert_eq!(
        code.tabs[0].key, "diff:task-1:src/main.rs",
        "检查点页签的内部键不能当成路径改掉"
    );
    assert_eq!(code.active_tab.as_deref(), Some("diff:task-1:src/main.rs"));
}

#[test]
fn sync_switch_retargets_the_dock_instead_of_rebuilding_it() {
    let workbench = include_str!("../shell/workbench.rs").replace("\r\n", "\n");
    let sync = function_body(&workbench, "pub(crate) fn sync_workbench_workspace");
    assert!(
        sync.contains("retarget_docked_code_workspace"),
        "切换工作区必须走保留编辑区的换根路径"
    );
    assert!(
        !sync.contains("prepare_code_context") && !sync.contains("release_code_context"),
        "sync 不能再重建或释放代码上下文，否则页签会被清空"
    );

    let retarget = include_str!("../pages/code/retarget.rs").replace("\r\n", "\n");
    let body = function_body(&retarget, "pub(crate) fn retarget_docked_code_workspace");
    assert!(
        body.contains("retarget_tab_paths"),
        "换根前必须把旧页签改成绝对路径，保存才写回原文件"
    );
    assert!(
        !body.contains("release_code_context") && !body.contains("self.code.tabs ="),
        "换根路径不能释放或清空编辑区页签"
    );
}
