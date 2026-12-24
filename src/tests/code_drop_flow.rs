//! 系统文件拖放：编辑区 / 资源管理器落点与工作区内外路径拆分（从 `code.rs` 拆出）。

use crate::pages::code::model::code_drop_plan;

#[test]
fn editor_pane_accepts_files_dropped_from_the_os() {
    let editor = include_str!("../pages/code/editor.rs");
    assert!(
        editor.contains(".on_drop::<ExternalPaths>"),
        "编辑区必须挂系统文件拖放的落点（ADR-179）"
    );
    assert!(
        editor.contains(".drag_over::<ExternalPaths>"),
        "拖动文件悬停在编辑区上时要有落点底色"
    );
    assert!(
        editor.contains("request_open_outside_files"),
        "拖入的工作区外文件必须先进确认层（ADR-181）"
    );
    let model = include_str!("../pages/code/model.rs");
    assert!(
        model.contains("relative_from_absolute"),
        "拖入的绝对路径必须经工作区相对路径检查后才能直接打开"
    );
}

#[test]
fn explorer_folders_accept_files_dropped_from_the_os() {
    let explorer = include_str!("../pages/code/explorer.rs");
    assert!(
        explorer.contains("drop_code_files_into"),
        "资源管理器文件夹行必须接受系统拖放并复制文件（ADR-182）"
    );
    assert!(
        explorer.contains(".on_drop::<ExternalPaths>"),
        "资源管理器面板与文件夹行都要挂拖放落点"
    );
    assert!(
        explorer.contains(".drag_over::<ExternalPaths>"),
        "拖到文件夹行 / 面板上要有落点底色"
    );
    assert!(
        explorer.contains("copy_files_into"),
        "复制要交给 code-rs 的沙箱校验函数，不在 UI 里手写 fs::copy"
    );
    assert!(
        explorer.contains("stop_propagation"),
        "文件夹行接管拖放后要停止冒泡，避免根面板再复制一遍到根目录"
    );
}

#[test]
fn dropped_files_split_into_workspace_and_outside_paths() {
    let base = std::env::temp_dir().join(format!(
        "ngy-code-drop-plan-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let root = base.join("ws");
    std::fs::create_dir_all(root.join("src")).unwrap();
    let inside = root.join("src").join("main.rs");
    let outside = base.join("notes.txt");
    std::fs::write(&inside, b"fn main() {}").unwrap();
    std::fs::write(&outside, b"notes").unwrap();

    let (relative, outside_paths) = code_drop_plan(&root, &[inside.clone(), outside.clone()]);
    assert_eq!(relative, vec!["src/main.rs".to_string()]);
    let expected = code_rs::absolute_code_path(&outside).unwrap();
    assert_eq!(outside_paths, vec![expected]);
    assert!(!outside_paths[0].contains('\\'), "{:?}", outside_paths);
    // 根目录自身不是工作区文件，也拿不到可打开的绝对页签。
    let (relative, outside_paths) = code_drop_plan(&root, std::slice::from_ref(&root));
    assert!(relative.is_empty());
    assert_eq!(
        outside_paths,
        vec![code_rs::absolute_code_path(&root).unwrap()]
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn outside_files_are_only_read_after_the_confirmation_modal() {
    let outside = include_str!("../pages/code/outside.rs");
    assert!(outside.contains("codeOutsideTitle"));
    assert!(outside.contains("confirm_code_outside_prompt"));
    assert!(
        outside.contains("if self.open_outside"),
        "记住决定后直接打开，否则先挂确认层"
    );
    let page = include_str!("../pages/code/page.rs");
    assert!(
        page.contains("code_outside_modal"),
        "确认层必须挂在编程模式整页根上"
    );
}
