use std::fs;
use std::path::PathBuf;

use code_rs::{
    CodeError, OpenCommand, RevealCommand, absolute_code_path, copy_files_into,
    is_absolute_code_path, open_absolute_in_default_app, open_command, open_in_default_app,
    open_url_in_default_app, read_absolute_file, read_file, relative_from_absolute,
    relative_to_root, resolve_in_workspace, reveal_absolute_in_file_manager, reveal_command,
    stat_absolute_file, stat_file, workspace_root, write_absolute_file, write_html_preview_file,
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
fn copy_files_into_copies_into_workspace_folder_without_overwriting() {
    let base = temp_dir("copy");
    let root = base.join("ws");
    fs::create_dir_all(root.join("docs")).unwrap();
    let dropped = base.join("notes.txt");
    let dropped_dir = base.join("folder");
    fs::create_dir_all(&dropped_dir).unwrap();
    fs::write(&dropped, b"hello").unwrap();

    let copied = copy_files_into(&root, "docs", &[dropped.clone(), dropped_dir.clone()]).unwrap();
    assert_eq!(copied.dir, "docs");
    assert_eq!(copied.copied, vec!["docs/notes.txt".to_string()]);
    assert_eq!(
        fs::read_to_string(root.join("docs").join("notes.txt")).unwrap(),
        "hello"
    );

    // 同名已存在是 409，且在写任何文件前就被拒绝：源目录不会覆盖目标。
    fs::write(root.join("docs").join("notes.txt"), b"keep").unwrap();
    assert_eq!(
        copy_files_into(&root, "docs", &[dropped.clone()]).unwrap_err(),
        CodeError::conflict("notes.txt already exists.")
    );
    assert_eq!(
        fs::read_to_string(root.join("docs").join("notes.txt")).unwrap(),
        "keep"
    );

    // 同一批里两个同名文件也不能互相覆盖：第二份先报冲突。
    let other = base.join("other");
    fs::create_dir_all(&other).unwrap();
    let same_a = other.join("same.txt");
    let same_b = base.join("same.txt");
    fs::write(&same_a, b"a").unwrap();
    fs::write(&same_b, b"b").unwrap();
    assert_eq!(
        copy_files_into(&root, "", &[same_a, same_b]).unwrap_err(),
        CodeError::conflict("same.txt already exists.")
    );
    assert!(!root.join("same.txt").exists());

    // 目标目录必须存在且在工作区内（沙箱照旧）；源必须存在。
    assert_eq!(
        copy_files_into(&root, "missing", &[dropped.clone()]).unwrap_err(),
        CodeError::not_found("Folder not found.")
    );
    assert_eq!(
        copy_files_into(&root, "../outside", &[dropped.clone()]).unwrap_err(),
        CodeError::forbidden()
    );
    assert_eq!(
        copy_files_into(&root, "docs", &[base.join("nope.txt")]).unwrap_err(),
        CodeError::not_found("File not found.")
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
fn absolute_code_path_normalises_and_rejects_relative() {
    let base = temp_dir("absolute-path");
    let file = base.join("notes.txt");
    fs::write(&file, b"hello").unwrap();
    let absolute = absolute_code_path(&file).unwrap();
    assert!(is_absolute_code_path(&absolute), "{absolute}");
    assert!(absolute.ends_with("/notes.txt"), "{absolute}");
    assert!(!absolute.contains('\\'), "{absolute}");
    // Relative strings stay workspace paths: no absolute form, not outside.
    assert_eq!(absolute_code_path(std::path::Path::new("relative/notes.txt")), None);
    assert!(!is_absolute_code_path("relative/notes.txt"));
    assert!(!is_absolute_code_path(""));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn absolute_file_helpers_work_outside_the_root_and_refuse_relative_paths() {
    let base = temp_dir("absolute-files");
    let outside = base.join("outside.txt");
    fs::write(&outside, b"old").unwrap();
    let absolute = absolute_code_path(&outside).unwrap();

    let file = read_absolute_file(&absolute).unwrap();
    assert_eq!(file.path, absolute);
    assert_eq!(file.content, "old");
    assert_eq!(file.size, 3);
    assert_eq!(stat_absolute_file(&absolute).unwrap().size, 3);

    let written = write_absolute_file(&absolute, "new text").unwrap();
    assert_eq!(written.path, absolute);
    assert_eq!(written.size, 8);
    assert_eq!(fs::read_to_string(&outside).unwrap(), "new text");

    // 相对串、空串与 `..` 不走这条路：确认层之外没有再开一个沙箱口子。
    for bad in ["outside.txt", "../outside.txt", "", "src/main.py"] {
        assert_eq!(
            read_absolute_file(bad).unwrap_err(),
            CodeError::forbidden(),
            "{bad}"
        );
        assert_eq!(
            write_absolute_file(bad, "x").unwrap_err(),
            CodeError::forbidden(),
            "{bad}"
        );
        assert_eq!(
            stat_absolute_file(bad).unwrap_err(),
            CodeError::forbidden(),
            "{bad}"
        );
        assert_eq!(
            open_absolute_in_default_app(bad).unwrap_err(),
            CodeError::forbidden(),
            "{bad}"
        );
        assert_eq!(
            reveal_absolute_in_file_manager(bad).unwrap_err(),
            CodeError::forbidden(),
            "{bad}"
        );
    }

    // 不存在 / 目录是 404；二进制不再解码成有损文本，只返回大小与标记（ADR-201）。
    let missing = absolute_code_path(&base.join("missing.txt")).unwrap();
    assert_eq!(
        read_absolute_file(&missing),
        Err(CodeError::not_found("File not found."))
    );
    let folder = base.join("folder");
    fs::create_dir_all(&folder).unwrap();
    let folder = absolute_code_path(&folder).unwrap();
    assert_eq!(
        read_absolute_file(&folder),
        Err(CodeError::not_found("File not found."))
    );
    let binary = base.join("binary.bin");
    fs::write(&binary, [0u8, 1, 2, 3]).unwrap();
    let binary = absolute_code_path(&binary).unwrap();
    let binary = read_absolute_file(&binary).unwrap();
    assert!(binary.binary);
    assert_eq!(binary.size, 4);
    assert!(binary.content.is_empty());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn non_utf8_text_and_late_nul_bytes_are_not_shown_as_text() {
    let base = temp_dir("binary");
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();

    // Valid UTF-8 (including multibyte text) stays editable text.
    fs::write(root.join("hello.txt"), "你好, editor\n").unwrap();
    let hello = read_file(&root, "hello.txt").unwrap();
    assert!(!hello.binary);
    assert_eq!(hello.content, "你好, editor\n");

    // GBK / Latin-1 bytes are an unsupported text encoding, not lossy text.
    fs::write(root.join("latin1.txt"), b"caf\xe9\n").unwrap();
    let latin1 = read_file(&root, "latin1.txt").unwrap();
    assert!(latin1.binary);
    assert!(latin1.content.is_empty());

    // UTF-16 contains NUL bytes and gets the same card.
    fs::write(root.join("utf16.txt"), [0xff, 0xfe, b'a', 0, b'b', 0]).unwrap();
    let utf16 = read_file(&root, "utf16.txt").unwrap();
    assert!(utf16.binary);
    assert!(utf16.content.is_empty());

    // A NUL after the source's 8 KiB sniff window is still binary.
    let mut late = vec![b'a'; 9000];
    late.push(0);
    fs::write(root.join("late.bin"), late).unwrap();
    let late = read_file(&root, "late.bin").unwrap();
    assert!(late.binary);
    assert_eq!(late.size, 9001);
    assert!(late.content.is_empty());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn utf8_sequence_split_across_read_chunks_stays_text() {
    let base = temp_dir("utf8-split");
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    // 8 KiB sniff window ends inside the three-byte UTF-8 sequence for 你.
    let mut bytes = vec![b'a'; 8191];
    bytes.extend_from_slice("你".as_bytes());
    bytes.extend_from_slice(b"tail");
    fs::write(root.join("split.txt"), &bytes).unwrap();

    let file = read_file(&root, "split.txt").unwrap();
    assert!(!file.binary);
    assert_eq!(file.size, 8191 + 3 + 4);
    assert!(file.content.ends_with("你tail"));
    let _ = fs::remove_dir_all(&base);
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
