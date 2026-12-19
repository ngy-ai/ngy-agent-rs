//! `fixtures/overview.json` / `events.json` / `memories.json`: what the real
//! Python store answered on a copy of `fixtures/overview.sql`, field by field.
//!
//! The input database is frozen in the repository (ADR-264): the live
//! `monitor_tasks.db` changes every time the app runs, and comparing against it
//! turned these tests red whenever a session, task or memory was added.

use super::*;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("overview.json");
    let text = std::fs::read_to_string(path).expect("fixtures/overview.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// The tool catalog lives in its own fixture: 32 descriptions would bury the
/// row queries above, and it is not a query anyway.
fn tool_fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("tools.json");
    let text = std::fs::read_to_string(&path).expect("fixtures/tools.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// `Object.keys(properties)` as node spells it. `serde_json`'s objects are sorted,
/// so the order a schema declares its parameters in cannot be read back from
/// `tools.json` — only from the script that ran the source expression.
fn parameter_fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("tool_parameters.json");
    let text = std::fs::read_to_string(&path).expect("fixtures/tool_parameters.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// The frozen input database, rebuilt in memory from the committed SQL dump.
/// Both sides describe the same rows: `snapshot_overview_db.py` froze them and
/// `dump_overview.py` ran the Python store on a copy of the same dump.
///
/// Loading 1.8 MB of SQL takes about two seconds in a debug build, so the
/// tests share one in-memory store instead of rebuilding it eleven times.
fn store() -> MutexGuard<'static, Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE
        .get_or_init(|| {
            Mutex::new(
                Store::from_dump(include_str!("../../fixtures/overview.sql"))
                    .expect("fixtures/overview.sql loads"),
            )
        })
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn to_json<T: Serialize + ?Sized>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).expect("serialises")
}

#[test]
fn sessions_match_the_python_store() {
    let store = store();
    let got = to_json(&store.list_sessions().expect("list_sessions"));
    assert_eq!(got, fixture()["sessions"]);
}

#[test]
fn workspaces_match_the_python_store() {
    let store = store();
    let got = to_json(&store.list_workspaces().expect("list_workspaces"));
    assert_eq!(got, fixture()["workspaces"]);
}

#[test]
fn every_task_matches_the_python_store() {
    let store = store();
    let got = to_json(&store.list_tasks(None).expect("list_tasks"));
    assert_eq!(got, fixture()["tasks_all"]);
}

#[test]
fn tasks_by_session_match_the_python_store() {
    let store = store();
    let fixture = fixture();
    let by_session = fixture["tasks_by_session"].as_object().expect("a map");
    assert!(!by_session.is_empty(), "the fixture must carry sessions");
    for (session_id, expected) in by_session {
        let got = to_json(&store.list_tasks(Some(session_id)).expect("list_tasks"));
        assert_eq!(&got, expected, "session {session_id}");
    }
}

#[test]
fn agents_match_the_python_store() {
    let store = store();
    let got = to_json(&store.list_agents().expect("list_agents"));
    assert_eq!(got, fixture()["agents"]);
}

#[test]
fn providers_match_the_python_store() {
    let store = store();
    let got = to_json(&store.list_providers().expect("list_providers"));
    assert_eq!(got, fixture()["providers"]);
}

#[test]
fn models_match_the_python_store() {
    let store = store();
    let got = to_json(&store.list_models().expect("list_models"));
    assert_eq!(got, fixture()["models"]);
}

#[test]
fn mcp_servers_match_the_python_store() {
    let store = store();
    let got = to_json(&store.list_mcp_servers().expect("list_mcp_servers"));
    assert_eq!(got, fixture()["mcp_servers"]);
}

/// The catalog is not read from the database, so this is the only thing that
/// can catch a tool added to the Python registry and forgotten here.
/// The tools are built in code, not selected from a table, so the port can
/// only carry a copy — and the copy is generated from this fixture. Comparing
/// the whole table (text, gate, category, file, arity) is what keeps it from
/// drifting into a plausible-looking invention.
#[test]
fn tool_catalog_matches_the_python_registry() {
    let expected = tool_fixture();
    let expected_tools = expected["tools"].as_array().expect("tools is an array");
    assert_eq!(expected_tools.len(), TOOLS.len(), "tool count");
    let parameters = parameter_fixture();
    let declared = |name: &str| {
        parameters["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .find(|tool| tool["name"] == name)
            .map(|tool| tool["parameter_names"].clone())
            .unwrap_or_else(|| panic!("{name} is in tool_parameters.json"))
    };
    let mut parameter_total = 0;
    for (index, expected) in expected_tools.iter().enumerate() {
        let actual = &TOOLS[index];
        let name = expected["name"].as_str().expect("name");
        assert_eq!(actual.name, name, "tool {index}");
        assert_eq!(
            actual.description,
            expected["description_en"].as_str().expect("description_en"),
            "{name} description"
        );
        assert_eq!(
            actual.description_zh,
            expected["description_zh"].as_str().expect("description_zh"),
            "{name} description_zh"
        );
        assert_eq!(
            to_json(actual.agent_ids),
            expected["agent_ids"],
            "{name} agent_ids"
        );
        assert_eq!(
            actual.permission,
            expected["permission"].as_str().expect("permission"),
            "{name} permission"
        );
        assert_eq!(to_json(actual.scopes), expected["scopes"], "{name} scopes");
        assert_eq!(
            actual.category,
            expected["category"].as_str().expect("category"),
            "{name} category"
        );
        assert_eq!(
            actual.has_preview,
            expected["has_preview"].as_bool().expect("has_preview"),
            "{name} has_preview"
        );
        assert_eq!(
            actual.source,
            expected["source"].as_str().expect("source"),
            "{name} source"
        );
        assert_eq!(
            actual.parameter_count(),
            expected["parameter_count"]
                .as_u64()
                .expect("parameter_count") as usize,
            "{name} parameter_count"
        );
        // Every parameter name, in the order the schema declares them: the
        // blacklist form's picker offers exactly this list (ADR-047), so a name
        // lost or reordered here is a rule the form cannot write.
        let names: Vec<&str> = actual.params.iter().map(|param| param.name).collect();
        assert_eq!(to_json(&names), declared(name), "{name} parameters");
        parameter_total += actual.params.len();
    }
    assert_eq!(parameter_total, 115, "the registry's total parameter count");
}

/// Who may call a tool is a join, not a column: `tool_names == None` means
/// every registered tool while `[]` means none. Checking the join against the
/// store is what distinguishes those two.
#[test]
fn tool_agent_bindings_match_the_python_join() {
    let store = store();
    let agents = store.list_agents().expect("list_agents");
    let expected = tool_fixture();
    for expected in expected["tools"].as_array().expect("tools") {
        let name = expected["name"].as_str().expect("name");
        let tool = TOOLS
            .iter()
            .find(|tool| tool.name == name)
            .unwrap_or_else(|| panic!("{name} is in TOOLS"));
        let got: Vec<&str> = agents
            .iter()
            .filter(|agent| tool.enabled_by(agent))
            .map(|agent| agent.agent_id.as_str())
            .collect();
        assert_eq!(to_json(&got), expected["agent_ids"], "{name} agent_ids");
    }
}

/// What each argument *is* — its type, its required flag, its own description —
/// plus the one schema the dialog prints verbatim instead of laying out.
///
/// `tool_detail.json` is the page's `normalizeParameters` and its
/// `JSON.stringify(parameters, null, 2)` run over the route's rows (ADR-048), so
/// this compares the catalog to the page's normalization rather than to the raw
/// schema: `ty` is that function's `" | "` join (and its `"any"` fallback), and
/// `required` is membership in the schema's list, not a field of the property.
#[test]
fn tool_arguments_match_the_normalized_schema() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("tool_detail.json");
    let text = std::fs::read_to_string(&path).expect("fixtures/tool_detail.json is readable");
    let fixture: serde_json::Value = serde_json::from_str(&text).expect("fixture is JSON");
    let form_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("tool_test_form.json");
    let form_text = std::fs::read_to_string(&form_path).expect("tool_test_form.json is readable");
    let form: serde_json::Value = serde_json::from_str(&form_text).expect("form fixture is JSON");
    let form_tools = form["tools"].as_array().expect("form tools");
    assert_eq!(form_tools.len(), TOOLS.len(), "form tool count");
    let cases = fixture["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), TOOLS.len(), "tool count");
    let mut total = 0;
    let mut printed = Vec::new();
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let tool = TOOLS
            .iter()
            .find(|tool| tool.name == name)
            .unwrap_or_else(|| panic!("{name} is in TOOLS"));
        let expected = case["params"].as_array().expect("params");
        assert_eq!(tool.params.len(), expected.len(), "{name} argument count");
        for (param, expected) in tool.params.iter().zip(expected) {
            assert_eq!(
                param.name,
                expected["name"].as_str().expect("name"),
                "{name} argument name"
            );
            assert_eq!(
                param.ty,
                expected["type"].as_str().expect("type"),
                "{name}.{} type",
                param.name
            );
            assert_eq!(
                param.required,
                expected["required"].as_bool().expect("required"),
                "{name}.{} required",
                param.name
            );
            assert_eq!(
                param.description,
                expected["description"].as_str().expect("description"),
                "{name}.{} description",
                param.name
            );
        }
        // Defaults/enums come from `tool_test_form.json`, evaluated by the source's
        // own `normalizeParameters` / `initialValues`, so the catalog carries what
        // the form starts with rather than a second guess at the schema.
        let form_tool = form_tools
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("{name} is in tool_test_form.json"));
        let form_params = form_tool["params"].as_array().expect("form params");
        assert_eq!(form_params.len(), tool.params.len(), "{name} form params");
        for (param, expected) in tool.params.iter().zip(form_params) {
            assert_eq!(param.name, expected["name"].as_str().expect("name"));
            match (&param.default_value, &expected["default_value"]) {
                (None, serde_json::Value::Null) => {}
                (Some(got), serde_json::Value::String(want)) => {
                    assert_eq!(got, want, "{name}.{} default_value", param.name)
                }
                (got, want) => panic!(
                    "{name}.{} default_value: catalog {got:?}, fixture {want:?}",
                    param.name
                ),
            }
            assert_eq!(
                to_json(param.options),
                expected["options"],
                "{name}.{} options",
                param.name
            );
            let initial = form_tool["initial_values"][param.name]
                .as_str()
                .unwrap_or_else(|| panic!("{name}.{} initial value", param.name));
            assert_eq!(
                param.default_value.unwrap_or(""),
                initial,
                "{name}.{} initial form value",
                param.name
            );
        }
        total += tool.params.len();
        match (tool.empty_schema_json, case["empty_schema"].as_str()) {
            (None, None) => {}
            (Some(got), Some(expected)) => {
                assert_eq!(got, expected, "{name} printed schema");
                printed.push(name);
            }
            (got, expected) => panic!("{name}: catalog {got:?}, fixture {expected:?}"),
        }
    }
    assert_eq!(
        total,
        fixture["param_total"].as_u64().expect("param_total") as usize
    );
    assert_eq!(total, 115, "the registry's total argument count");
    assert_eq!(
        printed,
        vec!["task_list"],
        "the one schema the dialog prints raw"
    );
}

/// The logs live in their own fixture: 7,681 event lines are 2 MB of metadata
/// and would bury the queries above.
#[test]
fn events_match_the_python_store() {
    let store = store();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("events.json");
    let text = std::fs::read_to_string(path).expect("fixtures/events.json is readable");
    let fixture: serde_json::Value = serde_json::from_str(&text).expect("fixture is JSON");
    let by_task = fixture["events_by_task"].as_object().expect("a map");
    assert!(!by_task.is_empty(), "the fixture must carry tasks");
    for (task_id, expected) in by_task {
        let got = to_json(&store.list_events(task_id).expect("list_events"));
        assert_eq!(&got, expected, "task {task_id}");
    }
}

/// The library and its switches. `config` is judged against
/// `_load_memory_config`, not against the settings row: the clamp (a stored 0
/// reports 4000) exists only in that loader, so a port that read the row
/// directly would look right and disagree with the prompt the agent builds.
#[test]
fn memories_match_the_python_store() {
    let store = store();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("memories.json");
    let text = std::fs::read_to_string(path).expect("fixtures/memories.json is readable");
    let fixture: serde_json::Value = serde_json::from_str(&text).expect("fixture is JSON");
    let got = to_json(&store.list_memories().expect("list_memories"));
    assert_eq!(got, fixture["memories"]);
    let got = to_json(&store.memory_config().expect("memory_config"));
    assert_eq!(got, fixture["config"]);
}
