//! MCP 工具试调表单的纯规则，对照 `mcp_tool_test_form.json`——那份夹具由
//! web-admin 的 `normalizeParameters` / `initialValues` / `buildArguments`
//! 在真实源码上求值得到（见 `dao-rs/fixtures/gen_mcp_tool_test_form.mjs`）。

use serde_json::Value;

use crate::pages::mcp_tool_test::McpToolTestResult;
use crate::tool_test::*;
use crate::*;

fn form_fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("dao-rs")
        .join("fixtures")
        .join("mcp_tool_test_form.json");
    let text = std::fs::read_to_string(&path).expect("mcp_tool_test_form.json is readable");
    serde_json::from_str(&text).expect("mcp_tool_test_form.json is valid JSON")
}

fn display_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => js_string(other),
    }
}

fn schema_params(data: &Value, label: &str) -> Vec<McpParam> {
    let row = data["schemas"]
        .as_array()
        .expect("schemas")
        .iter()
        .find(|row| row["label"].as_str() == Some(label))
        .unwrap_or_else(|| panic!("{label} is in mcp_tool_test_form.json"));
    normalize_parameters(&row["schema"])
}

#[test]
fn mcp_form_metadata_matches_the_source_normalization() {
    let data = form_fixture();
    for row in data["schemas"].as_array().expect("schemas") {
        let label = row["label"].as_str().expect("label");
        let params = normalize_parameters(&row["schema"]);
        let expected_params = row["params"].as_array().expect("params");
        assert_eq!(params.len(), expected_params.len(), "{label} param count");
        for (param, expected) in params.iter().zip(expected_params) {
            assert_eq!(
                param.name,
                expected["name"].as_str().unwrap(),
                "{label} name"
            );
            assert_eq!(
                param.ty,
                display_text(&expected["type"]),
                "{label}.{} type",
                param.name
            );
            assert_eq!(
                param.description,
                display_text(&expected["description"]),
                "{label}.{} description",
                param.name
            );
            assert_eq!(
                param.required,
                expected["required"].as_bool().unwrap(),
                "{label}.{} required",
                param.name
            );
            assert_eq!(
                param.default_value,
                expected.get("default_value").cloned(),
                "{label}.{} default",
                param.name
            );
            let options: Vec<String> = expected["options"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_string())
                .collect();
            assert_eq!(param.options, options, "{label}.{} options", param.name);
        }
        assert_eq!(
            Value::Object(mcp_initial_values(&params)),
            row["initial_values"],
            "{label} initial values"
        );
        for (param, expected) in params.iter().zip(row["inputs"].as_array().expect("inputs")) {
            assert_eq!(param.name, expected["name"].as_str().unwrap());
            let kind = match mcp_input_kind(param) {
                ToolInputKind::Select => "select",
                ToolInputKind::Textarea => "textarea",
                ToolInputKind::Input => "input",
            };
            assert_eq!(
                kind,
                expected["kind"].as_str().unwrap(),
                "{label}.{} input kind",
                param.name
            );
            assert_eq!(
                mcp_input_placeholder(param),
                expected["placeholder"].as_str().unwrap(),
                "{label}.{} placeholder",
                param.name
            );
            let choices: Vec<String> = expected["choices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_string())
                .collect();
            assert_eq!(
                mcp_input_options(param),
                choices,
                "{label}.{} choices",
                param.name
            );
        }
    }
}

#[test]
fn mcp_argument_building_matches_the_source_cases() {
    let data = form_fixture();
    for case in data["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().expect("label");
        let params = schema_params(&data, case["schema"].as_str().expect("schema"));
        let values = case["values"].as_object().expect("values");
        let ordered: Vec<String> = params
            .iter()
            .map(|param| {
                values
                    .get(&param.name)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            })
            .collect();
        let built = build_mcp_arguments(&params, &ordered);
        if let Some(expected) = case.get("expected_error") {
            let error = match built {
                Err(error) => error,
                Ok(_) => panic!("{label}: expected error, got success"),
            };
            let kind = match expected["kind"].as_str().expect("kind") {
                "missing" => ToolArgumentErrorKind::Missing,
                "number" => ToolArgumentErrorKind::Number,
                "json" => ToolArgumentErrorKind::Json,
                other => panic!("{label}: unknown error kind {other}"),
            };
            assert_eq!(error.kind, kind, "{label}");
            assert_eq!(
                error.name,
                expected["name"].as_str().expect("name"),
                "{label}"
            );
        } else {
            let arguments = built.unwrap_or_else(|error| {
                panic!(
                    "{label}: expected success, got {:?} {}",
                    error.kind, error.name
                )
            });
            assert_eq!(
                Value::Object(arguments),
                case["expected_arguments"],
                "{label}"
            );
        }
    }
}

#[test]
fn mcp_tool_test_result_clips_like_the_route() {
    let long = McpToolTestResult::from_call(mcp_probe::McpToolCallResult {
        ok: true,
        tool: "dump".to_string(),
        result: "x".repeat(agent_rs::tool_test::MAX_RESULT_CHARS + 7),
        error: String::new(),
        duration_ms: 12,
    });
    assert!(long.ok);
    assert!(long.truncated);
    assert!(long.result.ends_with("... (7 more characters)"));
    assert_eq!(long.duration_ms, 12);

    let short = McpToolTestResult::from_call(mcp_probe::McpToolCallResult {
        ok: false,
        tool: "fail".to_string(),
        result: String::new(),
        error: "it broke".to_string(),
        duration_ms: 3,
    });
    assert!(!short.ok);
    assert!(!short.truncated);
    assert_eq!(short.error, "it broke");
    assert!(short.result.is_empty());
}

#[test]
fn probe_dialog_wires_the_tool_test_view() {
    let probe = include_str!("../pages/mcp_probe_modal.rs");
    let view = include_str!("../pages/mcp_tool_test.rs");
    assert!(probe.contains("mcp_tool_test_body"));
    assert!(probe.contains("pick_mcp_tool"));
    assert!(view.contains("run_mcp_tool_test"));
    assert!(view.contains("mcp_probe::call_server_tool"));
    assert!(view.contains("build_mcp_arguments"));
}
