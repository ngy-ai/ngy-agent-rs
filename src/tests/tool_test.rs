//! The tool test form's rules judged against `tool_test_form.json`, whose values
//! came from running the web admin's own `normalizeParameters`, `initialValues`
//! and `buildArguments` over the real registry fixture.

use crate::tool_test::*;
use crate::*;

fn form_fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("dao-rs")
        .join("fixtures")
        .join("tool_test_form.json");
    let text = std::fs::read_to_string(&path).expect("tool_test_form.json is readable");
    serde_json::from_str(&text).expect("tool_test_form.json is valid JSON")
}

fn tool_by_name(name: &str) -> &'static ToolSpec {
    dao_rs::TOOLS
        .iter()
        .find(|tool| tool.name == name)
        .unwrap_or_else(|| panic!("{name} is in TOOLS"))
}

#[test]
fn form_metadata_matches_the_source_normalization() {
    let fixture = form_fixture();
    let tools = fixture["tools"].as_array().expect("tools");
    assert_eq!(tools.len(), dao_rs::TOOLS.len());
    for expected_tool in tools {
        let name = expected_tool["name"].as_str().expect("name");
        let tool = tool_by_name(name);
        let params = expected_tool["params"].as_array().expect("params");
        assert_eq!(params.len(), tool.params.len(), "{name} param count");
        let initial = expected_tool["initial_values"]
            .as_object()
            .expect("initial");
        for (param, expected) in tool.params.iter().zip(params) {
            assert_eq!(param.name, expected["name"].as_str().unwrap());
            match (&param.default_value, &expected["default_value"]) {
                (None, serde_json::Value::Null) => {}
                (Some(got), serde_json::Value::String(want)) => {
                    assert_eq!(got, want, "{name}.{} default", param.name)
                }
                (got, want) => panic!("{name}.{} default: {got:?} vs {want:?}", param.name),
            }
            let expected_options: Vec<&str> = expected["options"]
                .as_array()
                .expect("options")
                .iter()
                .map(|value| value.as_str().expect("option string"))
                .collect();
            assert_eq!(
                param.options,
                expected_options.as_slice(),
                "{name}.{} options",
                param.name
            );
            assert_eq!(
                input_kind(param) == ToolInputKind::Select,
                expected["input"] == "select",
                "{name}.{} select kind",
                param.name
            );
            assert_eq!(
                input_kind(param) == ToolInputKind::Textarea,
                expected["input"] == "textarea",
                "{name}.{} textarea kind",
                param.name
            );
            assert_eq!(
                input_kind(param) == ToolInputKind::Input,
                expected["input"] == "input",
                "{name}.{} input kind",
                param.name
            );
            assert_eq!(
                input_placeholder(param),
                expected["placeholder"].as_str().expect("placeholder"),
                "{name}.{} placeholder",
                param.name
            );
            let expected_initial = initial
                .get(param.name)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_else(|| panic!("{name}.{} initial value", param.name));
            assert_eq!(
                param.default_value.unwrap_or(""),
                expected_initial,
                "{name}.{} initial value",
                param.name
            );
            let expected_choices: Vec<&str> = if expected["input"] == "select" {
                if expected_options.is_empty() {
                    vec!["true", "false"]
                } else {
                    expected_options.clone()
                }
            } else {
                Vec::new()
            };
            assert_eq!(
                input_options(param),
                expected_choices,
                "{name}.{} choices",
                param.name
            );
        }
    }
}

#[test]
fn argument_building_matches_the_source_cases() {
    let fixture = form_fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 24);
    for case in cases {
        let label = case["label"].as_str().expect("label");
        let tool_name = case["tool"].as_str().expect("tool");
        let tool = tool_by_name(tool_name);
        let values = case["values"].as_object().expect("values");
        let ordered: Vec<String> = tool
            .params
            .iter()
            .map(|param| {
                values
                    .get(param.name)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string()
            })
            .collect();
        let built = build_tool_arguments(tool, &ordered);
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
            let message = tool_argument_error_message(Lang::En, &error);
            assert!(
                message.ends_with(&format!(": {}", error.name)),
                "{label}: {message}"
            );
        } else {
            let arguments = built.unwrap_or_else(|error| {
                panic!(
                    "{label}: expected success, got {:?} {}",
                    error.kind, error.name
                )
            });
            assert_eq!(
                serde_json::Value::Object(arguments),
                case["expected_arguments"],
                "{label}"
            );
        }
    }
}
