//! 数据库与便携模式的路径选择（ADR-285 / ADR-290 / ADR-292）：同级原仓库、
//! 用户数据目录与 exe 旁的便携布局。

use agent_rs::app_dirs::PORTABLE_MARKER;

use crate::pages::tasks::composer_draft::{COMPOSER_STATE_FILE, composer_store_path_for};
use crate::pages::tasks::composer_rich::attachments_dir_for;
use crate::*;

/// 默认库路径不能残留 `..`：从原仓的 `rust/` junction 构建时，`rust\..\ngy-py-agent`
/// 会被 Win32 按字面归一化成 `ngy-py-agent\ngy-py-agent`，SQLite 报打不开库。
#[test]
fn the_default_database_path_is_resolved_not_lexical() {
    let base = std::env::temp_dir().join(format!("ngy-db-path-{}", std::process::id()));
    let manifest = base.join("projects").join("ngy-rust-agent");
    std::fs::create_dir_all(&manifest).unwrap();
    let expected = base
        .join("projects")
        .join("ngy-py-agent")
        .join("monitor_tasks.db");
    std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
    std::fs::write(&expected, "").unwrap();
    let resolved = default_database_path(&manifest);
    assert!(
        !resolved
            .components()
            .any(|part| part == std::path::Component::ParentDir),
        "默认库路径不该带 ..：{}",
        resolved.display()
    );
    assert!(!resolved.to_string_lossy().starts_with(r"\\?\"));
    assert_eq!(
        dunce::canonicalize(&resolved).unwrap(),
        dunce::canonicalize(&expected).unwrap()
    );
    std::fs::remove_dir_all(&base).unwrap();
}

/// 发布包换到没有原 Python 仓的机器：同级目录不存在时，默认库落到用户数据
/// 目录，而不是编译期那台机器上的 `E:\projects\ngy-py-agent`（ADR-285）。
#[test]
fn the_default_database_falls_back_to_user_data_without_the_python_repo() {
    let base = std::env::temp_dir().join(format!("ngy-db-fallback-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let sibling = base
        .join("projects")
        .join("ngy-py-agent")
        .join("monitor_tasks.db");
    let user_dir = base.join("local").join("ngy-rust-agent");

    assert_eq!(
        choose_database_path(None, &sibling, Some(&user_dir)),
        user_dir.join("monitor_tasks.db"),
        "没有原仓库时应落到用户数据目录"
    );

    std::fs::create_dir_all(sibling.parent().unwrap()).unwrap();
    assert_eq!(
        choose_database_path(None, &sibling, Some(&user_dir)),
        sibling,
        "原仓库目录存在时继续用原库，数据不搬家"
    );

    let orphan = base.join("elsewhere").join("monitor_tasks.db");
    assert_eq!(
        choose_database_path(None, &orphan, None),
        orphan,
        "没有用户目录可推时保留旧路径"
    );
    std::fs::remove_dir_all(&base).unwrap();
}

/// 便携模式（ADR-290）：exe 同目录放着 `portable.txt` 标记或已有
/// `monitor_tasks.db` 时，库跟着 exe 走，压过同级原仓库与用户数据目录；
/// 空目录两者都没有时不算便携，同名目录也不当成库文件。
#[test]
fn portable_database_sits_beside_the_exe_when_marked_or_present() {
    let base = std::env::temp_dir().join(format!("ngy-db-portable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let exe_dir = base.join("ngy-agent-0.1.0-windows-x64");
    std::fs::create_dir_all(&exe_dir).unwrap();
    let sibling = base.join("ngy-py-agent").join("monitor_tasks.db");
    std::fs::create_dir_all(sibling.parent().unwrap()).unwrap();
    let user_dir = base.join("local").join("ngy-rust-agent");

    assert_eq!(
        choose_database_path(Some(&exe_dir), &sibling, Some(&user_dir)),
        sibling,
        "exe 旁既没有库也没有标记时不进便携模式"
    );

    let marker = exe_dir.join(PORTABLE_MARKER);
    std::fs::write(&marker, "").unwrap();
    let portable = exe_dir.join("monitor_tasks.db");
    assert_eq!(
        choose_database_path(Some(&exe_dir), &sibling, Some(&user_dir)),
        portable,
        "portable.txt 标记让空目录第一次启动就落到 exe 旁"
    );
    std::fs::remove_file(&marker).unwrap();

    std::fs::write(&portable, "").unwrap();
    assert_eq!(
        choose_database_path(Some(&exe_dir), &sibling, Some(&user_dir)),
        portable,
        "exe 旁已有 monitor_tasks.db 时优先用它"
    );

    std::fs::remove_file(&portable).unwrap();
    std::fs::create_dir_all(&portable).unwrap();
    assert_eq!(
        choose_database_path(Some(&exe_dir), &sibling, Some(&user_dir)),
        sibling,
        "同名目录不是数据库文件，不触发便携模式"
    );
    std::fs::remove_dir_all(&base).unwrap();
}

/// `database_path` 把当前 exe 的目录交给便携判断（ADR-290）：在测试 exe 的
/// 目录临时放一个 `portable.txt`，解析结果应落到该目录的 `monitor_tasks.db`。
/// 同一条便携判定也把 `ui.json` 放到 exe 旁（ADR-292）。这条钉的是
/// `current_exe()` 的接线，纯函数测试覆盖不到。
#[test]
fn database_path_uses_the_running_exe_directory_in_portable_mode() {
    assert!(
        std::env::var_os("NGY_DB").is_none(),
        "NGY_DB 会盖过便携模式，跑测试时不要设置它"
    );
    assert!(
        std::env::var_os("NGY_UI").is_none(),
        "NGY_UI 会盖过便携模式，跑测试时不要设置它"
    );
    struct RemoveOnDrop(PathBuf);
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let exe = std::env::current_exe().expect("test exe path");
    let exe_dir = exe.parent().expect("test exe dir");
    let marker = exe_dir.join(PORTABLE_MARKER);
    let existed = marker.exists();
    if !existed {
        std::fs::write(&marker, "").expect("write portable marker beside test exe");
    }
    let _guard = if existed {
        None
    } else {
        Some(RemoveOnDrop(marker.clone()))
    };
    let resolved = database_path();
    assert_eq!(
        dunce::simplified(&resolved),
        dunce::simplified(&exe_dir.join("monitor_tasks.db")),
        "exe 旁的 portable.txt 应让默认库落到 exe 目录"
    );
    assert_eq!(
        ui_state_path().map(|path| dunce::simplified(&path).to_path_buf()),
        Some(dunce::simplified(&exe_dir.join(UI_STATE_FILE)).to_path_buf()),
        "exe 旁的 portable.txt 应让 ui.json 也落到 exe 目录"
    );
}

/// 便携模式（ADR-292）：`ui.json` 跟着 exe 走，`composer.json` 与
/// `attachments/` 从它同目录派生；非便携模式仍落在 `%APPDATA%\ngy-rust-agent`。
#[test]
fn ui_state_prefers_the_exe_directory_in_portable_mode() {
    let exe_dir = PathBuf::from("C:/portable/ngy-agent");
    let config = PathBuf::from("C:/Users/me/AppData/Roaming");
    assert_eq!(
        choose_ui_state_path(Some(&exe_dir), Some(&config)),
        Some(exe_dir.join(UI_STATE_FILE)),
        "便携模式下 ui.json 落在 exe 旁"
    );
    assert_eq!(
        choose_ui_state_path(None, Some(&config)),
        Some(config.join("ngy-rust-agent").join(UI_STATE_FILE)),
        "非便携模式仍在 %APPDATA%\\ngy-rust-agent"
    );
    assert_eq!(choose_ui_state_path(None, None), None);
    assert_eq!(
        composer_store_path_for(&exe_dir.join(UI_STATE_FILE)),
        exe_dir.join(COMPOSER_STATE_FILE),
        "composer.json 跟着 ui.json 同目录"
    );
    assert_eq!(
        attachments_dir_for(&exe_dir.join(UI_STATE_FILE)),
        Some(exe_dir.join("attachments")),
        "附件目录跟着 ui.json 同目录"
    );
}
