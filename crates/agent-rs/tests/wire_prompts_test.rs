//! Fixture tests for the pure helpers and prompts, captured from the Python code
//! with `fixtures/gen_executor.py`.

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;

use agent_rs::agents_md::{
    AgentsMdSettings, append_project_instructions, format_instructions, load_instructions,
};
use agent_rs::file_access::default_workspace_root;
use agent_rs::messages::{
    parse_tool_calls, tool_fallback_parse, tool_title, with_base_dir, with_history,
};
use agent_rs::modes::{build_system_prompt, build_system_prompt_from_agent};
use agent_rs::streaming::{StreamAccumulator, StreamDelta, ToolCallFragment};
use dao_rs::Agent;
use serde_json::{Value, json};

const WIRE: &str = include_str!("../fixtures/wire.json");
const PROMPTS: &str = include_str!("../fixtures/prompts.json");

fn parse_json(text: &str) -> Value {
    serde_json::from_str(text).expect("fixture is valid JSON")
}

#[test]
fn parse_tool_calls_matches_the_source() {
    let fixture = parse_json(WIRE);
    for case in fixture["parse_cases"].as_array().unwrap() {
        let calls = parse_tool_calls(&case["message"]);
        let expected = case["calls"].as_array().unwrap();
        assert_eq!(expected.len(), calls.len(), "case {case}");
        for (want, got) in expected.iter().zip(calls.iter()) {
            assert_eq!(want[0].as_str().unwrap(), got.name);
            assert_eq!(&want[1], &Value::Object(got.arguments.clone()));
            assert_eq!(want[2].as_str().unwrap(), got.id);
        }
    }
}

#[test]
fn fallback_parse_matches_the_source() {
    let fixture = parse_json(WIRE);
    for case in fixture["fallback"].as_array().unwrap() {
        let content = case["content"].as_str().unwrap();
        let parsed = tool_fallback_parse(content);
        match &case["parsed"] {
            Value::Null => assert!(parsed.is_none(), "case {content}"),
            expected => {
                let parsed = parsed.unwrap_or_else(|| panic!("case {content}"));
                assert_eq!(expected[0].as_str().unwrap(), parsed.name);
                assert_eq!(&expected[1], &Value::Object(parsed.arguments));
                assert!(!parsed.id.is_empty());
            }
        }
    }
}

#[test]
fn tool_titles_match_the_source() {
    let fixture = parse_json(WIRE);
    for case in fixture["titles"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let arguments = case["arguments"].as_object().unwrap();
        assert_eq!(
            case["title"].as_str().unwrap(),
            tool_title(name, arguments),
            "title for {name}"
        );
    }
}

#[test]
fn streaming_fold_matches_the_source() {
    let fixture = parse_json(WIRE);
    for case in fixture["stream"].as_array().unwrap() {
        let ticks = [100.0_f64, 100.1, 100.25, 100.6];
        let position = Cell::new(0_usize);
        let clock = move || {
            let index = position.get();
            position.set(index + 1);
            ticks.get(index).copied().unwrap_or(100.6)
        };
        let mut accumulator = StreamAccumulator::new(clock);
        for raw in case["deltas"].as_array().unwrap() {
            let mut delta = StreamDelta::default();
            if let Some(text) = raw.get("content").and_then(Value::as_str) {
                delta.content = text.to_string();
            }
            if let Some(text) = raw.get("reasoning").and_then(Value::as_str) {
                delta.reasoning = text.to_string();
            }
            if let Some(reason) = raw.get("finish_reason").and_then(Value::as_str) {
                delta.finish_reason = Some(reason.to_string());
            }
            if let Some(usage) = raw.get("usage").and_then(Value::as_object) {
                delta.usage = Some(usage.clone());
            }
            if let Some(calls) = raw.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    delta.tool_calls.push(ToolCallFragment {
                        index: call.get("index").and_then(Value::as_i64).unwrap_or(0),
                        id: call
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        name: call
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        arguments: call
                            .get("arguments")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    });
                }
            }
            accumulator.feed(delta);
        }
        let completion = accumulator.result();
        assert_eq!(&case["message"], &completion.message);
        assert_eq!(
            case["finish_reason"].as_str().map(str::to_string),
            completion.finish_reason
        );
        assert_eq!(
            &case["usage"],
            &completion.usage.clone().unwrap_or(Value::Null)
        );
        assert_eq!(
            case["chunk_count"].as_u64().unwrap() as usize,
            completion.chunk_count
        );
        assert_eq!(case["first_token_ms"].as_i64(), completion.first_token_ms);
        assert_eq!(
            case["duration_ms"].as_i64().unwrap(),
            completion.duration_ms
        );
        assert_eq!(
            &case["raw_response"],
            &completion.raw_response("fake-model", "")
        );
    }
}

#[test]
fn history_merging_and_base_dir_blocks_match_the_source() {
    let fixture = parse_json(WIRE);
    let merged = with_history(
        &[
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "new"}),
        ],
        &[
            json!({"role": "user", "content": "old"}),
            json!({"role": "assistant", "content": "old answer"}),
        ],
    );
    assert_eq!(fixture["with_history"]["system"], Value::Array(merged));
    let merged = with_history(
        &[json!({"role": "user", "content": "q"})],
        &[
            json!({"role": "user", "content": "old"}),
            json!({"role": "assistant", "content": "old answer"}),
        ],
    );
    assert_eq!(fixture["with_history"]["no_system"], Value::Array(merged));

    let cases = fixture["with_base_dir"].as_array().unwrap();
    assert_eq!(
        cases[0]["result"].as_str().unwrap(),
        with_base_dir(cases[0]["prompt"].as_str().unwrap(), Some("E:/ws/project"))
    );
    let rust_root = default_workspace_root(false)
        .to_string_lossy()
        .replace('\\', "/");
    let python_root = cases[1]["default_root"].as_str().unwrap();
    let expected = cases[1]["result"]
        .as_str()
        .unwrap()
        .replace(python_root, &rust_root);
    assert_eq!(expected, with_base_dir("P", Some("   ")));
}

#[test]
fn mode_and_agent_prompts_match_the_source() {
    let fixture = parse_json(PROMPTS);
    for case in fixture["mode_prompts"].as_array().unwrap() {
        let agent_id = case["agent_id"].as_str().unwrap();
        let enable_tools = case["enable_tools"].as_bool().unwrap();
        assert_eq!(
            case["prompt"].as_str().unwrap(),
            build_system_prompt(agent_id, enable_tools),
            "mode {agent_id} tools={enable_tools}"
        );
    }
    for case in fixture["agent_prompts"].as_array().unwrap() {
        let raw = &case["agent"];
        let agent = Agent {
            agent_id: raw["id"].as_str().unwrap().to_string(),
            name: String::new(),
            icon: String::new(),
            description: String::new(),
            system_prompt: raw["system_prompt"].as_str().unwrap().to_string(),
            tool_names: raw["tool_names"].as_array().map(|names| {
                names
                    .iter()
                    .map(|name| name.as_str().unwrap().to_string())
                    .collect()
            }),
            skill_names: raw["skill_names"]
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap().to_string())
                .collect(),
            mcp_servers: Vec::new(),
            is_builtin: false,
            created_at: String::new(),
            updated_at: String::new(),
        };
        let enable_tools = case["enable_tools"].as_bool().unwrap();
        assert_eq!(
            case["prompt"].as_str().unwrap(),
            build_system_prompt_from_agent(&agent, enable_tools),
            "agent {}",
            agent.agent_id
        );
    }
}

fn temp_workspace(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("agent-rs-{tag}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn agents_md_instructions_match_the_source() {
    let fixture = parse_json(PROMPTS);
    let spec = &fixture["agents_md"];
    let workspace = temp_workspace("agents-md");
    fs::write(
        workspace.join("AGENTS.md"),
        spec["root_content"].as_str().unwrap(),
    )
    .unwrap();
    fs::create_dir_all(workspace.join("sub").join("deep")).unwrap();
    fs::write(
        workspace.join("sub").join("AGENTS.md"),
        spec["root_text"].as_str().unwrap(),
    )
    .unwrap();
    fs::write(
        workspace.join("sub").join("deep").join("AGENT.md"),
        spec["deep_text"].as_str().unwrap(),
    )
    .unwrap();
    fs::create_dir_all(workspace.join("node_modules")).unwrap();
    fs::write(workspace.join("node_modules").join("AGENTS.md"), "skip me").unwrap();
    fs::create_dir_all(workspace.join(".hidden")).unwrap();
    fs::write(workspace.join(".hidden").join("AGENTS.md"), "skip hidden").unwrap();

    let base_dir = workspace.to_string_lossy().to_string();
    let instructions = load_instructions(Some(&base_dir), Some(AgentsMdSettings::default()))
        .expect("instructions");
    assert_eq!(
        spec["format"].as_str().unwrap(),
        format_instructions(&instructions)
    );
    assert_eq!(
        spec["appended"].as_str().unwrap(),
        append_project_instructions("BASE", &instructions)
    );
    assert!(
        load_instructions(
            Some(&base_dir),
            Some(AgentsMdSettings {
                enabled: false,
                max_bytes: 32768
            })
        )
        .is_none()
    );
    fs::remove_dir_all(workspace).ok();
}
