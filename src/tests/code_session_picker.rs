//! 编程模式会话切换器（ADR-277）：从 `code_session_picker.json` 重放
//! `App.jsx` 的工作区过滤与 `CodeSessionPicker.jsx` 的排序，并检查菜单项。

use std::path::PathBuf;

use serde_json::Value;

use crate::pages::tasks::code_session_picker::{
    code_session_menu_items, code_sessions_for_workspace, order_code_sessions,
};
use crate::*;

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("dao-rs/fixtures/code_session_picker.json");
    let text = std::fs::read_to_string(&path).expect("code_session_picker.json");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn session_from(value: &Value) -> Session {
    Session {
        session_id: value["session_id"].as_str().unwrap().to_string(),
        name: value["name"].as_str().unwrap().to_string(),
        workspace_id: value["workspace_id"].as_str().map(str::to_string),
        created_at: value["created_at"].as_str().unwrap().to_string(),
        updated_at: value["updated_at"].as_str().unwrap().to_string(),
        task_count: value["task_count"].as_i64().unwrap(),
    }
}

fn ids(sessions: &[&Session]) -> Vec<String> {
    sessions
        .iter()
        .map(|session| session.session_id.clone())
        .collect()
}

#[test]
fn workspace_filter_and_ordering_match_the_source() {
    let fixture = fixture();
    let all: Vec<Session> = fixture["ordering"]["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(session_from)
        .collect();
    let expected_all: Vec<String> = fixture["ordering"]["orderedIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids(&order_code_sessions(&all)), expected_all);

    for case in fixture["workspaceCases"].as_array().unwrap() {
        let workspace_id = case["workspaceId"].as_str().unwrap();
        let filtered: Vec<String> = case["filteredIds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        let ordered: Vec<String> = case["orderedIds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        let filtered_refs = code_sessions_for_workspace(&all, workspace_id);
        assert_eq!(
            ids(&filtered_refs),
            ordered,
            "workspace {workspace_id:?}"
        );
        let mut got_members: Vec<String> = ids(&filtered_refs);
        got_members.sort();
        let mut expected_members = filtered;
        expected_members.sort();
        assert_eq!(
            got_members, expected_members,
            "workspace {workspace_id:?} membership"
        );
        let items = code_session_menu_items(&all, workspace_id, None, Lang::ZhCn);
        assert_eq!(
            items
                .iter()
                .map(|item| item.session_id.clone())
                .collect::<Vec<_>>(),
            ordered,
            "workspace {workspace_id:?}"
        );
    }
}

#[test]
fn menu_items_carry_name_count_and_active_flag() {
    let all = vec![
        Session {
            session_id: "s-1".to_string(),
            name: String::new(),
            workspace_id: Some("w-1".to_string()),
            created_at: "2026-12-01T00:00:00+00:00".to_string(),
            updated_at: "2026-12-02T00:00:00+00:00".to_string(),
            task_count: 3,
        },
        Session {
            session_id: "s-2".to_string(),
            name: "对话二".to_string(),
            workspace_id: Some("w-1".to_string()),
            created_at: "2026-12-03T00:00:00+00:00".to_string(),
            updated_at: "2026-12-04T00:00:00+00:00".to_string(),
            task_count: 0,
        },
        Session {
            session_id: "s-other".to_string(),
            name: "别的".to_string(),
            workspace_id: Some("w-2".to_string()),
            created_at: "2026-12-05T00:00:00+00:00".to_string(),
            updated_at: "2026-12-06T00:00:00+00:00".to_string(),
            task_count: 9,
        },
    ];
    let items = code_session_menu_items(&all, "w-1", Some("s-1"), Lang::ZhCn);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].session_id, "s-2");
    assert_eq!(items[0].label, "对话二");
    assert_eq!(items[0].task_count, 0);
    assert!(!items[0].active);
    assert_eq!(items[1].session_id, "s-1");
    assert_eq!(items[1].label, tr(Lang::ZhCn, "sessionUntitled"));
    assert_eq!(items[1].task_count, 3);
    assert!(items[1].active);
}

#[test]
fn code_session_picker_is_wired_into_the_code_task_list_title() {
    let picker = include_str!("../pages/tasks/code_session_picker.rs");
    for needle in [
        "IconName::Clock",
        "codeSessionPick",
        "codeSessionEmpty",
        "sessionAdd",
        "select_console_session",
        "add_session_to_group",
        "TaskTab::Detail",
    ] {
        assert!(picker.contains(needle), "picker missing {needle}");
    }
    let title = include_str!("../pages/tasks/task_list_title.rs");
    assert!(title.contains("code_mode: bool"));
    assert!(title.contains("self.code_session_picker(weak.clone())"));
    assert!(title.contains("session_title(session, lang)"));
    let agent = include_str!("../pages/code/agent_pane.rs");
    assert!(agent.contains("TaskRowLayout::Compact, true"));
    let assets = include_str!("../assets.rs");
    assert!(assets.contains("Clock"));
}
