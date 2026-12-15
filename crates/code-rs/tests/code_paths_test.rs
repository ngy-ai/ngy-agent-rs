use std::fs;
use std::path::PathBuf;

use code_rs::{
    CodeError, RevealCommand, relative_to_root, resolve_in_workspace, reveal_command,
    workspace_root,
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
