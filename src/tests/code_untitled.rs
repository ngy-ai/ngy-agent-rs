//! 未命名空白编辑器页签（ADR-232）：无路径页签的标题、另存为路径换算、
//! 换工作区保留，以及状态栏按钮在无页签时自动展开文件编辑区。

use crate::*;

fn untitled_tab(key: &str) -> CodeTab {
    CodeTab {
        key: key.to_string(),
        path: String::new(),
        saved: String::new(),
        content: CodeTabContent::Binary,
        size: 0,
        pinned: false,
        open_mode: CodeOpenMode::Text,
        editor_subscription: None,
        read_only: false,
        checkpoint_view: false,
    }
}

#[test]
fn untitled_tabs_have_no_path_and_numbered_localized_titles() {
    let tab = untitled_tab(&code_untitled_key(1));
    assert!(
        code_tab_is_untitled(&tab),
        "空路径 + untitled 前缀键是未命名页签"
    );
    assert!(tab.path.is_empty(), "未命名页签没有对应文件路径");
    assert_eq!(code_tab_file_name(&tab, Lang::En), "Untitled-1");
    assert_eq!(code_tab_file_name(&tab, Lang::ZhCn), "未命名-1");
    for lang in i18n::LOCALES {
        let name = code_tab_file_name(&tab, lang);
        assert!(
            !name.trim().is_empty() && name.contains('1') && name != "guiUntitledFile",
            "{} 缺未命名页签标题",
            lang.code()
        );
    }

    let mut file = untitled_tab("src/main.rs");
    file.path = "src/main.rs".to_string();
    assert!(!code_tab_is_untitled(&file), "普通文件页签不是未命名页签");
    assert_eq!(code_tab_file_name(&file, Lang::ZhCn), "main.rs");
    assert_eq!(code_untitled_key(7), "untitled:7");
}

#[test]
fn save_as_prefers_workspace_relative_path_and_keeps_outside_absolute() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let inside = root.join("notes/new-file.txt");
    let inside_text = inside.to_string_lossy().to_string();
    assert_eq!(
        code_save_as_tab_path(Some(root), &inside_text).as_deref(),
        Some("notes/new-file.txt"),
        "工作区里的另存为路径换算成相对路径"
    );
    let outside = if cfg!(windows) {
        "C:/Temp/ngy-untitled-save.txt"
    } else {
        "/tmp/ngy-untitled-save.txt"
    };
    let outside_tab = code_save_as_tab_path(Some(root), outside).expect("工作区外绝对路径");
    assert!(
        code_path_is_outside(&outside_tab),
        "工作区外另存为保留绝对路径"
    );
    assert!(
        code_save_as_tab_path(None, outside).is_some_and(|path| code_path_is_outside(&path)),
        "没有工作区上下文时仍可按绝对路径保存"
    );
}

#[test]
fn retargeting_keeps_untitled_tabs_and_their_key() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut code = CodeMode::default();
    code.tabs.push(untitled_tab("untitled:1"));
    code.active_tab = Some("untitled:1".to_string());

    code.retarget_tab_paths(root);

    assert_eq!(code.tabs[0].key, "untitled:1");
    assert_eq!(
        code.tabs[0].path, "",
        "切工作区不能把未命名页签变成路径页签"
    );
    assert_eq!(code.active_tab.as_deref(), Some("untitled:1"));
}

#[test]
fn file_pane_button_creates_an_untitled_editor_when_no_tab_is_active() {
    let state = include_str!("../shell/workbench/state.rs");
    let toggle_start = state
        .find("pub(crate) fn toggle_workbench_file_pane")
        .expect("文件编辑区按钮动作");
    let toggle = &state[toggle_start..];
    assert!(
        toggle.contains("ensure_file_editor_tab(window, cx)"),
        "显示文件编辑区时必须先保证有一个可画的活动页签"
    );

    let untitled = include_str!("../pages/code/untitled.rs");
    let ensure_start = untitled
        .find("pub(crate) fn ensure_file_editor_tab")
        .expect("ensure_file_editor_tab");
    let ensure = &untitled[ensure_start..];
    assert!(
        ensure.contains("open_untitled_code_tab(window, cx)"),
        "没有页签时打开未命名空白编辑器"
    );
    assert!(
        untitled.contains("EditorState::new(window, cx)"),
        "未命名页签使用空白文本编辑器"
    );
    assert!(
        untitled.contains("path: String::new()"),
        "未命名页签没有对应文件路径"
    );
    assert!(
        untitled.contains("crate::dialogs::save_file"),
        "未命名页签保存要走另存为对话框"
    );
    let editor = include_str!("../pages/code/editor.rs");
    assert!(
        editor.contains("begin_save_untitled_code_tab(&key, &value, window, cx)"),
        "Ctrl+S 对未命名页签应进入另存为"
    );
    let tabs = include_str!("../pages/code/editor_tabs.rs");
    assert!(
        tabs.contains("code_tab_file_name(tab, lang)"),
        "未命名页签在标签栏显示本地化标题"
    );
    let menu = include_str!("../pages/code/tab_menu.rs");
    assert!(
        menu.contains("untitled: code_tab_is_untitled(tab)")
            && menu.contains(".disabled(untitled)"),
        "未命名页签的右键菜单要置灰没有磁盘路径的操作"
    );
}
