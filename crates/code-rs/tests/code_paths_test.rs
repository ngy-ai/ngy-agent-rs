use std::fs;
use std::path::PathBuf;

use code_rs::{
    CodeError, OpenCommand, RevealCommand, open_command, open_in_default_app,
    open_url_in_default_app, relative_from_absolute, relative_to_root, resolve_in_workspace,
    reveal_command, stat_file, workspace_root, write_html_preview_file,
};

fn temp_dir(label: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "code-rs-paths-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&base).unwrap();
    base
}

#[test]
fn workspace_root_requires_existing_folder() {
    let base = temp_dir("root");
    assert_eq!(
        workspace_root("  ", &base),
        Err(CodeError::not_found("Workspace has no root folder."))
    );
    assert_eq!(
        workspace_root("missing", &base),
        Err(CodeError::not_found(
            "Workspace root folder does not exist."
        ))
    );
    fs::create_dir_all(base.join("workspace")).unwrap();
    let root = workspace_root("workspace", &base).unwrap();
    assert_eq!(root, dunce::canonicalize(base.join("workspace")).unwrap());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn workspace_root_expands_environment_and_home() {
    let base = temp_dir("expand");
    let custom = base.join("env-root");
    fs::create_dir_all(&custom).unwrap();
    unsafe { std::env::set_var("NGY_CODE_RS_TEST_ROOT", &custom) };
    let root = workspace_root("%NGY_CODE_RS_TEST_ROOT%", &base).unwrap();
    assert_eq!(root, dunce::canonicalize(&custom).unwrap());
    unsafe { std::env::remove_var("NGY_CODE_RS_TEST_ROOT") };

    let home = base.join("home");
    fs::create_dir_all(home.join("proj")).unwrap();
    unsafe { std::env::set_var("HOME", &home) };
    unsafe { std::env::set_var("USERPROFILE", &home) };
    let tilde = workspace_root("~/proj", &base).unwrap();
    assert_eq!(tilde, dunce::canonicalize(home.join("proj")).unwrap());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_rejects_escape_and_normalises_separators() {
    let base = temp_dir("resolve");
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    let resolved = resolve_in_workspace(&root, " src\\nested/../main.py ").unwrap();
    assert_eq!(resolved, root.join("src").join("main.py"));
    assert_eq!(
        resolve_in_workspace(&root, "../outside"),
        Err(CodeError::forbidden())
    );
    assert_eq!(
        resolve_in_workspace(&root, "src/../../outside"),
        Err(CodeError::forbidden())
    );
    assert_eq!(resolve_in_workspace(&root, " / ").unwrap(), root);
    assert_eq!(
        relative_to_root(&root, &root.join("src").join("main.py")).unwrap(),
        "src/main.py"
    );
    assert_eq!(relative_to_root(&root, &root).unwrap(), ".");
    assert_eq!(
        relative_to_root(&root, &base.join("other")).unwrap_err(),
        CodeError::forbidden()
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn dropped_absolute_path_maps_back_inside_the_root() {
    let base = temp_dir("drop");
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    let file = root.join("src").join("main.py");
    fs::write(&file, b"print(1)").unwrap();

    assert_eq!(
        relative_from_absolute(&root, &file).as_deref(),
        Some("src/main.py")
    );
    // `..` on a dropped path is resolved before the root check.
    let roundabout = root.join("src").join("..").join("src").join("main.py");
    assert_eq!(
        relative_from_absolute(&root, &roundabout).as_deref(),
        Some("src/main.py")
    );
    // The root itself and anything outside it are not workspace files.
    assert_eq!(relative_from_absolute(&root, &root), None);
    assert_eq!(relative_from_absolute(&root, &base), None);
    assert_eq!(
        relative_from_absolute(&root, &base.join("outside.txt")),
        None
    );
    // Windows casing is not a different folder.
    #[cfg(windows)]
    {
        let upper = PathBuf::from(file.to_string_lossy().to_uppercase());
        assert_eq!(
            relative_from_absolute(&root, &upper).as_deref(),
            Some("src/main.py")
        );
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn reveal_command_matches_platform() {
    let target = PathBuf::from("C:/work/demo.txt");
    let command = reveal_command(&target);
    if cfg!(windows) {
        match command {
            RevealCommand::WindowsLine(line) => {
                assert_eq!(line, "explorer /select,\"C:/work/demo.txt\"");
            }
            other => panic!("unexpected command: {other:?}"),
        }
    } else if cfg!(target_os = "macos") {
        assert_eq!(
            command,
            RevealCommand::Argv(vec![
                "open".to_string(),
                "-R".to_string(),
                "C:/work/demo.txt".to_string()
            ])
        );
    } else {
        assert_eq!(
            command,
            RevealCommand::Argv(vec!["xdg-open".to_string(), "C:/work".to_string()])
        );
    }
}

#[test]
fn stat_file_reports_size_and_refuses_missing_or_folders() {
    let base = temp_dir("stat");
    let root = base.join("ws");
    fs::create_dir_all(root.join("dir")).unwrap();
    fs::write(root.join("hello.txt"), b"hello").unwrap();

    let stat = stat_file(&root, "hello.txt").unwrap();
    assert_eq!(stat.path, "hello.txt");
    assert_eq!(stat.size, 5);
    assert_eq!(
        stat_file(&root, "missing.txt"),
        Err(CodeError::not_found("File not found."))
    );
    assert_eq!(
        stat_file(&root, "dir"),
        Err(CodeError::not_found("File not found."))
    );
    assert_eq!(
        stat_file(&root, "../outside"),
        Err(CodeError::forbidden())
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn open_command_matches_platform() {
    let target = PathBuf::from("C:/work/clip.mp4");
    let command = open_command(&target);
    if cfg!(windows) {
        assert_eq!(
            command,
            OpenCommand::WindowsStart("\"\" \"C:/work/clip.mp4\"".to_string())
        );
    } else if cfg!(target_os = "macos") {
        assert_eq!(
            command,
            OpenCommand::Argv(vec![
                "open".to_string(),
                "C:/work/clip.mp4".to_string()
            ])
        );
    } else {
        assert_eq!(
            command,
            OpenCommand::Argv(vec![
                "xdg-open".to_string(),
                "C:/work/clip.mp4".to_string()
            ])
        );
    }
}

#[test]
fn open_in_default_app_guards_the_workspace_without_spawning() {
    let base = temp_dir("open");
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    assert_eq!(
        open_in_default_app(&root, "missing.mp3"),
        Err(CodeError::not_found("File not found."))
    );
    assert_eq!(
        open_in_default_app(&root, "../outside.mp3"),
        Err(CodeError::forbidden())
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn open_url_in_default_app_rejects_unsafe_schemes_without_spawning() {
    for bad in [
        "javascript:alert(1)",
        "file:///C:/Windows/win.ini",
        "docs/other.html",
        "#section",
        "https://example.com/a b",
        "https://example.com/\"quoted\"",
        "",
    ] {
        assert!(open_url_in_default_app(bad).is_err(), "{bad}");
    }
}

#[test]
fn write_html_preview_file_writes_a_fresh_html_file_each_time() {
    let first = write_html_preview_file("<!doctype html><p>one</p>").unwrap();
    let second = write_html_preview_file("<!doctype html><p>two</p>").unwrap();
    assert_ne!(first, second);
    assert_eq!(
        first.extension().and_then(|extension| extension.to_str()),
        Some("html")
    );
    assert_eq!(
        fs::read_to_string(&first).unwrap(),
        "<!doctype html><p>one</p>"
    );
    assert_eq!(
        fs::read_to_string(&second).unwrap(),
        "<!doctype html><p>two</p>"
    );
    let _ = fs::remove_file(&first);
    let _ = fs::remove_file(&second);
}
