//! 任务台会话列工作区右键菜单的规则，对照 `workspace_menu.json`——那份夹具
//! 由 `gen_workspace_menu.mjs` 从 `SessionTabs.jsx`、`App.jsx`、
//! `WorkspaceManager.jsx` 的真函数与 JSX 求值得到（ADR-112）。

use crate::pages::tasks::workspace_menu::*;
use crate::*;

fn menu_fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("dao-rs")
        .join("fixtures")
        .join("workspace_menu.json");
    let text = std::fs::read_to_string(&path).expect("workspace_menu.json is readable");
    serde_json::from_str(&text).expect("workspace_menu.json is valid JSON")
}

fn workspaces_from(value: &serde_json::Value) -> Vec<Workspace> {
    value
        .as_array()
        .expect("workspaces array")
        .iter()
        .map(|row| Workspace {
            workspace_id: row["workspace_id"]
                .as_str()
                .expect("workspace_id")
                .to_string(),
            name: row["name"].as_str().unwrap_or("").to_string(),
            root_path: row["root_path"].as_str().unwrap_or("").to_string(),
            created_at: String::new(),
            updated_at: String::new(),
            session_count: 0,
        })
        .collect()
}

#[test]
fn group_menu_merges_context_and_dropdown_entries() {
    use crate::pages::tasks::workspace_menu::{GroupMenuEntry, group_menu_entries};
    let workspace = group_menu_entries(true);
    assert_eq!(
        workspace,
        vec![
            GroupMenuEntry::Fold,
            GroupMenuEntry::NewSession,
            GroupMenuEntry::Workspace(WorkspaceMenuEntry::CodeMode),
            GroupMenuEntry::Workspace(WorkspaceMenuEntry::Rename),
            GroupMenuEntry::Workspace(WorkspaceMenuEntry::ViewRoot),
            GroupMenuEntry::Workspace(WorkspaceMenuEntry::CopyRoot),
            GroupMenuEntry::Workspace(WorkspaceMenuEntry::Delete),
        ]
    );
    // 「任务」组没有工作区：右键菜单不挂，下拉只有两条组操作。
    assert_eq!(
        group_menu_entries(false),
        vec![GroupMenuEntry::Fold, GroupMenuEntry::NewSession]
    );
}

#[test]
fn menu_entries_match_the_source_order_labels_and_danger_class() {
    let fixture = menu_fixture();
    let expected = fixture["menu"].as_array().expect("menu");
    assert_eq!(WorkspaceMenuEntry::ALL.len(), expected.len());
    let copy_idle = fixture["copy_labels"]["idle"]
        .as_str()
        .expect("copy idle key");
    for (entry, item) in WorkspaceMenuEntry::ALL.iter().zip(expected) {
        assert_eq!(entry.is_danger(), item["danger"].as_bool().unwrap());
        let expected_key = match item["key"].as_str() {
            Some(key) => key,
            None => {
                assert_eq!(item["dynamic"].as_str(), Some("wsCopyLabel"));
                copy_idle
            }
        };
        assert_eq!(entry.locale_key(), expected_key);
    }
}

#[test]
fn copy_feedback_matches_the_source_duration_and_label_keys() {
    let fixture = menu_fixture();
    assert_eq!(
        WORKSPACE_COPY_FEEDBACK_MS,
        fixture["copy_feedback_ms"]
            .as_u64()
            .expect("copy_feedback_ms")
    );
    let labels = &fixture["copy_labels"];
    assert_eq!(labels["idle"].as_str(), Some("workspaceCopyRoot"));
    assert_eq!(labels["done"].as_str(), Some("workspaceCopyRootDone"));
    assert_eq!(labels["failed"].as_str(), Some("workspaceCopyRootFailed"));
    for lang in i18n::LOCALES {
        assert_eq!(
            workspace_copy_notice(lang),
            tr(lang, "workspaceCopyRootDone"),
            "copy notice for {:?}",
            lang
        );
        for key in [
            "workspaceCopyRoot",
            "workspaceCopyRootDone",
            "workspaceCopyRootFailed",
        ] {
            assert!(i18n::has_key(lang, key), "missing {key} for {lang:?}");
        }
    }
}

#[test]
fn rename_prompt_default_and_trim_match_source_cases() {
    let fixture = menu_fixture();
    for case in fixture["rename_cases"].as_array().expect("rename_cases") {
        let workspaces = workspaces_from(&case["workspaces"]);
        let id = case["workspace_id"].as_str().expect("workspace_id");
        let initial = workspace_rename_initial(&workspaces, id);
        assert_eq!(
            Some(initial.as_str()),
            case["prompt"]["initial"].as_str(),
            "prompt default for {case:?}"
        );
        assert_eq!(
            case["prompt"]["message"].as_str(),
            Some("[workspaceRenamePrompt]")
        );
        let expected = case["renamed"].as_array().expect("renamed");
        let Some(draft) = case["prompt_return"].as_str() else {
            // Cancelled prompt returns `null` before trimming.
            assert!(expected.is_empty(), "cancel must not rename: {case:?}");
            continue;
        };
        let renamed = workspace_rename_value(draft);
        if expected.is_empty() {
            assert_eq!(renamed, None, "blank must not rename: {case:?}");
        } else {
            assert_eq!(expected[0][0].as_str(), Some(id));
            assert_eq!(renamed.as_deref(), expected[0][1].as_str(), "{case:?}");
        }
    }
}

#[test]
fn root_view_snapshot_matches_source_cases() {
    let fixture = menu_fixture();
    for case in fixture["root_view_cases"]
        .as_array()
        .expect("root_view_cases")
    {
        let workspaces = workspaces_from(&case["workspaces"]);
        let id = case["workspace_id"].as_str().expect("workspace_id");
        let snapshot = workspace_root_snapshot(&workspaces, id);
        let dialog = &case["dialog"];
        if dialog.is_null() {
            assert_eq!(snapshot, None, "missing workspace must not open: {case:?}");
            assert_eq!(case["dialog_count"].as_u64(), Some(0));
        } else {
            assert_eq!(case["dialog_count"].as_u64(), Some(1));
            let expected = (
                dialog["name"].as_str().unwrap_or("").to_string(),
                dialog["rootPath"].as_str().unwrap_or("").to_string(),
            );
            assert_eq!(snapshot, Some(expected), "{case:?}");
        }
    }
}

#[test]
fn copy_root_text_and_feedback_timing_match_source_cases() {
    let fixture = menu_fixture();
    for case in fixture["copy_cases"].as_array().expect("copy_cases") {
        let workspaces = workspaces_from(&case["workspaces"]);
        let id = case["workspace_id"].as_str().expect("workspace_id");
        let copies = case["copies"].as_array().expect("copies");
        assert_eq!(copies.len(), 1);
        assert_eq!(
            Some(workspace_root_path(&workspaces, id).as_str()),
            copies[0].as_str(),
            "{case:?}"
        );
        // The source reports done/failed from `copyText`; gpui's clipboard write
        // has no failure return, so the desktop only produces the done branch.
        let copied = case["copied"].as_bool().expect("copied");
        let after_copy = case["states_after_copy"]
            .as_array()
            .expect("states_after_copy");
        assert_eq!(after_copy.len(), 1);
        assert_eq!(
            after_copy[0].as_str(),
            Some(if copied { "done" } else { "failed" })
        );
        let after_timeout = case["states_after_timeout"]
            .as_array()
            .expect("states_after_timeout");
        assert_eq!(
            after_timeout.last().and_then(|state| state.as_str()),
            Some("idle")
        );
        assert_eq!(
            case["timeout_ms"].as_u64(),
            Some(WORKSPACE_COPY_FEEDBACK_MS),
            "copy timer duration"
        );
    }
}

#[test]
fn delete_confirmation_is_plain_from_console_and_named_from_workspace_page() {
    let fixture = menu_fixture();
    let confirm = &fixture["delete_confirm"];
    assert_eq!(confirm["session_tabs"].as_str(), Some("CONFIRM"));
    assert_eq!(
        confirm["workspace_manager"].as_str(),
        Some("CONFIRM (Demo)")
    );
    let sentence = tr(Lang::En, "workspaceDeleteConfirm");
    assert_eq!(workspace_delete_question(Lang::En, None), sentence);
    assert_eq!(
        workspace_delete_question(Lang::En, Some("Demo")),
        format!("{sentence} (Demo)")
    );
}

#[test]
fn workspace_menu_labels_exist_in_every_language() {
    let fixture = menu_fixture();
    let mut keys: Vec<String> = fixture["menu"]
        .as_array()
        .expect("menu")
        .iter()
        .filter_map(|item| item["key"].as_str().map(str::to_string))
        .collect();
    for state in ["idle", "done", "failed"] {
        keys.push(
            fixture["copy_labels"][state]
                .as_str()
                .expect("copy label key")
                .to_string(),
        );
    }
    for key in [
        "workspaceRenamePrompt",
        "workspaceListRoot",
        "dialogClose",
        "modelFormCancel",
        "agentFormSave",
        "workspaceDeleteConfirm",
    ] {
        keys.push(key.to_string());
    }
    for lang in i18n::LOCALES {
        for key in &keys {
            assert!(i18n::has_key(lang, key), "missing {key} for {lang:?}");
        }
    }
}

/// 新建工作区后绑定的那条会话：取本工作区 `updated_at` 最新的；新目录没有
/// 会话时返回 `None`，由调用方写一条空会话（源 `ensureWorkspaceSession`）。
#[test]
fn new_workspace_binds_the_newest_session_or_none() {
    use crate::pages::tasks::newest_workspace_session;

    let session = |id: &str, workspace: Option<&str>, updated: &str| Session {
        session_id: id.to_string(),
        name: String::new(),
        workspace_id: workspace.map(str::to_string),
        created_at: "2026-12-01 00:00:00".to_string(),
        updated_at: updated.to_string(),
        task_count: 0,
    };
    let sessions = vec![
        session("old", Some("ws-1"), "2026-12-01 00:00:00"),
        session("new", Some("ws-1"), "2026-12-16 00:00:00"),
        session("other", Some("ws-2"), "2026-12-16 12:00:00"),
        session("orphan", None, "2026-12-16 13:00:00"),
    ];
    let bound = |workspace: &str| {
        newest_workspace_session(&sessions, workspace).map(|session| session.session_id.as_str())
    };
    assert_eq!(bound("ws-1"), Some("new"), "取最新更新的，不是最早建的");
    assert_eq!(bound("ws-2"), Some("other"));
    assert_eq!(bound("ws-new"), None, "新建的工作区没有会话，要写一条空的");
    assert!(newest_workspace_session(&[], "ws-1").is_none());
}

/// 只有工作台会话列的「+」新建才绑会话；工作区管理页的同名表单和任何编辑都不绑
/// （用户 2026-12-16 收窄的范围，ADR-168）。
#[test]
fn only_workbench_workspace_create_binds_a_session() {
    use crate::forms::workspace::bind_session_after_workspace_create;

    assert!(bind_session_after_workspace_create(None, true));
    assert!(!bind_session_after_workspace_create(None, false));
    assert!(!bind_session_after_workspace_create(Some("ws-1"), true));
    assert!(!bind_session_after_workspace_create(Some("ws-1"), false));
}
