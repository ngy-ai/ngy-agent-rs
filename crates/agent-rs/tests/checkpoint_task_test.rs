//! Checkpoint runtime and task-facade tests: the registry brackets mutating
//! tools, and the task API writes reverted status + event, reports conflicts,
//! and truncates a session from an edited/replayed turn.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use agent_rs::checkpoints::{
    delete_task_with_checkpoints_in, revert_task_in, task_change_diff_in, task_changes_in,
    truncate_session_from_task_in,
};
use agent_rs::events::EventEmitter;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolRegistry};
use checkpoint_rs::CheckpointStore;
use dao_rs::{Store, TaskCreate, TaskFinish, WorkspaceInput};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const SCHEMA: &str = "
    CREATE TABLE workspaces (
        workspace_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        root_path TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE sessions (
        session_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        workspace_id TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL,
        name TEXT NOT NULL DEFAULT '',
        provider TEXT NOT NULL,
        status TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        session_id TEXT,
        model_id TEXT,
        agent_id TEXT NOT NULL DEFAULT 'build',
        result TEXT
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL,
        timestamp TEXT NOT NULL,
        category TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        data TEXT NOT NULL,
        collapsed INTEGER NOT NULL DEFAULT 1
    );
    CREATE TABLE models (
        model_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        provider_id TEXT NOT NULL,
        supports_tool_calls INTEGER NOT NULL DEFAULT 1,
        supports_image_input INTEGER NOT NULL DEFAULT 0,
        thinking_mode INTEGER NOT NULL DEFAULT 0,
        max_input_tokens INTEGER NOT NULL DEFAULT 0,
        max_output_tokens INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("object arguments")
}

fn write_text(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent");
    }
    fs::write(path, text.as_bytes()).expect("write");
}

struct TaskEnvFixture {
    workspace: TempDir,
    checkpoint_root: TempDir,
    store: Store,
    session_id: String,
}

impl TaskEnvFixture {
    fn new() -> Self {
        let workspace = TempDir::new().expect("workspace");
        let checkpoint_root = TempDir::new().expect("checkpoint root");
        let store = Store::from_dump(SCHEMA).expect("schema");
        let created = store
            .create_workspace(WorkspaceInput {
                name: "ws".to_string(),
                root_path: workspace.path().to_string_lossy().into_owned(),
            })
            .expect("workspace");
        let session = store
            .create_session(Some("session"), Some(&created.workspace_id))
            .expect("session");
        Self {
            workspace,
            checkpoint_root,
            store,
            session_id: session.session_id,
        }
    }

    fn task(&self, query: &str) -> String {
        self.task_with_status(query, "success")
    }

    fn task_with_status(&self, query: &str, status: &str) -> String {
        let created = self
            .store
            .create_task(&TaskCreate {
                query: query.to_string(),
                provider: "openai".to_string(),
                session_id: Some(self.session_id.clone()),
                model_id: None,
                agent_id: "build".to_string(),
            })
            .expect("task");
        if status != "running" {
            self.store
                .finish_task(
                    &created.task_id,
                    &TaskFinish {
                        success: status == "success",
                        result: Some("Done.".to_string()),
                        status: Some(status.to_string()),
                    },
                )
                .expect("finish");
        }
        created.task_id
    }

    fn checkpoint(&self, task_id: &str) -> CheckpointStore {
        CheckpointStore::for_run_in(
            Some(&self.workspace.path().to_string_lossy()),
            task_id,
            Some(self.checkpoint_root.path()),
        )
        .expect("checkpoint store")
    }

    fn record(&self, task_id: &str, tool: &str, arguments: Value, mutate: impl FnOnce()) {
        let checkpoint = self.checkpoint(task_id);
        let arguments = args(arguments);
        checkpoint.begin(task_id, tool, &arguments);
        mutate();
        checkpoint.end(task_id, tool, &arguments);
    }

    fn root(&self) -> &Path {
        self.checkpoint_root.path()
    }
}

#[test]
fn registry_records_mutating_tools_and_undoes_them() {
    let workspace = TempDir::new().expect("workspace");
    let root = TempDir::new().expect("root");
    let ws = workspace.path();
    write_text(&ws.join("app.py"), "v0\n");
    let checkpoint = Arc::new(CheckpointStore::new(ws, Some(root.path())));
    let mut env = ToolEnv::new(Some(&ws.to_string_lossy()), PermissionMode::AutoApprove);
    env.task_id = "task-one".to_string();
    env.checkpoint = Some(checkpoint.clone());
    let registry = ToolRegistry::new(
        Arc::new(env),
        vec!["read_file".to_string(), "write_file".to_string()],
    );
    let emitter = EventEmitter::disabled();
    registry
        .execute_tool("read_file", &args(json!({"file_path": "app.py"})), &emitter)
        .expect("read");
    assert!(checkpoint.changes("task-one").is_empty());

    registry
        .execute_tool(
            "write_file",
            &args(json!({"file_path": "app.py", "content": "v1\n", "encoding": "utf-8"})),
            &emitter,
        )
        .expect("write");
    let changes = checkpoint.changes("task-one");
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "app.py");
    assert_eq!(changes[0].status, checkpoint_rs::STATUS_MODIFIED);
    let result = checkpoint.revert("task-one", None, false);
    assert_eq!(result.restored, vec!["app.py".to_string()]);
    assert_eq!(fs::read_to_string(ws.join("app.py")).unwrap(), "v0\n");
}

#[test]
fn changes_diff_revert_and_status_match_the_source() {
    let fixture = TaskEnvFixture::new();
    let task_id = fixture.task("make it work");
    write_text(&fixture.workspace.path().join("app.py"), "v0\n");
    fixture.record(
        &task_id,
        "write_file",
        json!({"file_path": "app.py"}),
        || write_text(&fixture.workspace.path().join("app.py"), "v1\n"),
    );
    let changes = task_changes_in(&fixture.store, &task_id, Some(fixture.root())).unwrap();
    assert!(changes.available);
    assert_eq!(changes.files.len(), 1);
    assert_eq!(changes.files[0].path, "app.py");
    let diff =
        task_change_diff_in(&fixture.store, &task_id, "app.py", Some(fixture.root())).unwrap();
    assert!(diff.diff.contains("-v0"));
    assert!(diff.diff.contains("+v1"));
    assert_eq!(diff.before.as_deref(), Some("v0\n"));
    assert_eq!(diff.after.as_deref(), Some("v1\n"));

    let reverted =
        revert_task_in(&fixture.store, &task_id, None, false, Some(fixture.root())).unwrap();
    assert_eq!(reverted.result.restored, vec!["app.py".to_string()]);
    assert!(reverted.result.clean());
    assert_eq!(reverted.status, "reverted");
    assert_eq!(
        fs::read_to_string(fixture.workspace.path().join("app.py")).unwrap(),
        "v0\n"
    );
    assert_eq!(
        fixture.store.task_status(&task_id).unwrap().as_deref(),
        Some("reverted")
    );
    let events = fixture.store.list_events(&task_id).unwrap();
    let event = events
        .iter()
        .find(|event| event.title == "Task reverted")
        .expect("revert event");
    assert_eq!(event.category, "debug");
    let data: Value = serde_json::from_str(
        &fixture
            .store
            .get_event_data(&event.event_id)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        data.as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec!["task_id", "restored", "conflicts", "skipped", "clean"]
    );
    assert!(data.get("status").is_none());
    assert!(
        task_changes_in(&fixture.store, &task_id, Some(fixture.root()))
            .unwrap()
            .files
            .is_empty()
    );
}

#[test]
fn conflicts_leave_the_task_success_and_force_restores_it() {
    let fixture = TaskEnvFixture::new();
    let task_id = fixture.task("touch two files");
    let ws = fixture.workspace.path();
    write_text(&ws.join("app.py"), "v0\n");
    write_text(&ws.join("second.py"), "s0\n");
    fixture.record(
        &task_id,
        "write_file",
        json!({"file_path": "app.py"}),
        || write_text(&ws.join("app.py"), "v1\n"),
    );
    fixture.record(
        &task_id,
        "write_file",
        json!({"file_path": "second.py"}),
        || write_text(&ws.join("second.py"), "s1\n"),
    );
    write_text(&ws.join("app.py"), "user edit\n");

    let changes = task_changes_in(&fixture.store, &task_id, Some(fixture.root())).unwrap();
    let app = changes
        .files
        .iter()
        .find(|file| file.path == "app.py")
        .unwrap();
    assert!(app.conflict);

    let partial =
        revert_task_in(&fixture.store, &task_id, None, false, Some(fixture.root())).unwrap();
    assert_eq!(partial.result.restored, vec!["second.py".to_string()]);
    assert_eq!(partial.result.conflicts, vec!["app.py".to_string()]);
    assert!(!partial.result.clean());
    assert_eq!(partial.status, "success");
    assert_eq!(
        fixture.store.task_status(&task_id).unwrap().as_deref(),
        Some("success")
    );
    assert_eq!(
        fs::read_to_string(ws.join("app.py")).unwrap(),
        "user edit\n"
    );
    assert_eq!(fs::read_to_string(ws.join("second.py")).unwrap(), "s0\n");

    let forced =
        revert_task_in(&fixture.store, &task_id, None, true, Some(fixture.root())).unwrap();
    assert_eq!(forced.result.restored, vec!["app.py".to_string()]);
    assert!(forced.result.clean());
    assert_eq!(forced.status, "reverted");
    assert_eq!(fs::read_to_string(ws.join("app.py")).unwrap(), "v0\n");
}

#[test]
fn truncation_reverts_and_removes_the_turn_and_every_later_turn() {
    let fixture = TaskEnvFixture::new();
    let ws = fixture.workspace.path();
    write_text(&ws.join("app.py"), "v0\n");
    let first = fixture.task("first");
    let second = fixture.task("second");
    let third = fixture.task("third");
    fixture.record(&first, "write_file", json!({"file_path": "app.py"}), || {
        write_text(&ws.join("app.py"), "v1\n")
    });
    let outcome = truncate_session_from_task_in(
        &fixture.store,
        &first,
        Some(&fixture.session_id),
        Some(fixture.root()),
    )
    .unwrap();
    assert!(outcome.deleted);
    assert!(outcome.blocked.is_empty());
    assert_eq!(
        outcome.removed,
        vec![first.clone(), second.clone(), third.clone()]
    );
    for task_id in [&first, &second, &third] {
        assert!(fixture.store.read_task(task_id).unwrap().is_none());
    }
    assert_eq!(fs::read_to_string(ws.join("app.py")).unwrap(), "v0\n");
    assert!(fixture.checkpoint(&first).changes(&first).is_empty());
}

#[test]
fn a_conflicted_file_blocks_edit_replay_and_delete() {
    let fixture = TaskEnvFixture::new();
    let ws = fixture.workspace.path();
    write_text(&ws.join("app.py"), "v0\n");
    let task_id = fixture.task("first");
    let later = fixture.task("later");
    fixture.record(
        &task_id,
        "write_file",
        json!({"file_path": "app.py"}),
        || write_text(&ws.join("app.py"), "v1\n"),
    );
    write_text(&ws.join("app.py"), "user edit\n");
    let outcome = truncate_session_from_task_in(
        &fixture.store,
        &task_id,
        Some(&fixture.session_id),
        Some(fixture.root()),
    )
    .unwrap();
    assert!(!outcome.deleted);
    assert_eq!(outcome.blocked, vec!["app.py".to_string()]);
    assert!(outcome.removed.is_empty());
    assert!(fixture.store.read_task(&task_id).unwrap().is_some());
    assert!(fixture.store.read_task(&later).unwrap().is_some());
    assert_eq!(
        fs::read_to_string(ws.join("app.py")).unwrap(),
        "user edit\n"
    );
}

#[test]
fn deleting_a_task_forgets_its_checkpoint_history() {
    let fixture = TaskEnvFixture::new();
    let task_id = fixture.task("first");
    write_text(&fixture.workspace.path().join("app.py"), "v0\n");
    fixture.record(
        &task_id,
        "write_file",
        json!({"file_path": "app.py"}),
        || write_text(&fixture.workspace.path().join("app.py"), "v1\n"),
    );
    assert!(
        delete_task_with_checkpoints_in(&fixture.store, &task_id, Some(fixture.root())).unwrap()
    );
    assert!(fixture.store.read_task(&task_id).unwrap().is_none());
    assert!(
        CheckpointStore::for_run_in(
            Some(&fixture.workspace.path().to_string_lossy()),
            &task_id,
            Some(fixture.root()),
        )
        .unwrap()
        .changes(&task_id)
        .is_empty()
    );
}

#[test]
fn a_missing_workspace_reports_checkpointing_disabled() {
    let workspace = TempDir::new().expect("workspace");
    let checkpoint_root = TempDir::new().expect("checkpoint root");
    let store = Store::from_dump(SCHEMA).expect("schema");
    let missing = workspace.path().join("gone");
    let created = store
        .create_workspace(WorkspaceInput {
            name: "ws".to_string(),
            root_path: missing.to_string_lossy().into_owned(),
        })
        .expect("workspace");
    let session = store
        .create_session(Some("session"), Some(&created.workspace_id))
        .expect("session");
    let task = store
        .create_task(&TaskCreate {
            query: "q".to_string(),
            provider: "openai".to_string(),
            session_id: Some(session.session_id),
            model_id: None,
            agent_id: "build".to_string(),
        })
        .expect("task");
    let changes = task_changes_in(&store, &task.task_id, Some(checkpoint_root.path())).unwrap();
    assert!(!changes.available);
    assert_eq!(changes.reason, "Checkpointing is disabled for this run.");
    assert!(changes.files.is_empty());
    let error = revert_task_in(
        &store,
        &task.task_id,
        None,
        false,
        Some(checkpoint_root.path()),
    )
    .unwrap_err();
    assert_eq!(error, "Checkpointing is disabled for this run.");
}
