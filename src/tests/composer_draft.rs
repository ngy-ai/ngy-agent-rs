//! 输入区草稿与模型记忆（ADR-276）：从 `composer_memory.json` 重放
//! `composerDraft.js` / `composerModelMemory.js` 的语义，并覆盖 Rust 侧的
//! token 清洗与 `composer.json` 往返。

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::pages::tasks::composer::effective_model_id;
use crate::pages::tasks::composer_draft::{
    COMPOSER_STATE_FILE, ComposerDraft, ComposerDraftToken, ComposerStore,
    composer_store_from_json, composer_store_path_for, composer_store_to_json,
    has_composer_content, resolve_remembered_model, sanitize_draft,
};
use crate::pages::tasks::composer_rich::{ComposerToken, file_token_label};
use crate::*;

fn fixture() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dao-rs/fixtures/composer_memory.json");
    let text = std::fs::read_to_string(&path).expect("composer_memory.json");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn model(model_id: &str) -> Model {
    Model {
        model_id: model_id.to_string(),
        name: String::new(),
        provider_id: String::new(),
        provider_name: String::new(),
        protocol: String::new(),
        base_url: String::new(),
        supports_tool_calls: false,
        supports_image_input: false,
        thinking_mode: false,
        max_input_tokens: 0,
        max_output_tokens: 0,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

const SESSION_PREFIX: &str = "web-admin.composerModel.session.";
const WORKSPACE_PREFIX: &str = "web-admin.composerModel.workspace.";

fn store_from_local_storage(entries: &serde_json::Map<String, Value>) -> ComposerStore {
    let mut store = ComposerStore::default();
    for (key, value) in entries {
        let Some(model_id) = value.as_str() else {
            continue;
        };
        if let Some(id) = key.strip_prefix(SESSION_PREFIX) {
            store
                .session_models
                .insert(id.to_string(), model_id.to_string());
        } else if let Some(id) = key.strip_prefix(WORKSPACE_PREFIX) {
            store
                .workspace_models
                .insert(id.to_string(), model_id.to_string());
        }
    }
    store
}

fn storage_snapshot(store: &ComposerStore) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (id, model_id) in &store.session_models {
        out.insert(format!("{SESSION_PREFIX}{id}"), model_id.clone());
    }
    for (id, model_id) in &store.workspace_models {
        out.insert(format!("{WORKSPACE_PREFIX}{id}"), model_id.clone());
    }
    out
}

fn file_token(
    text: &str,
    start: usize,
    end: usize,
    display: &str,
    from: u32,
    to: u32,
) -> ComposerDraftToken {
    ComposerDraftToken {
        id: format!("file:{display}#{from}-{to}"),
        start,
        end,
        text: text.to_string(),
        label: file_token_label(display, from, to),
        token: ComposerToken::File {
            display: display.to_string(),
            path: PathBuf::from(format!("C:/ws/{display}")),
            from,
            to,
        },
    }
}

#[test]
fn model_memory_matches_the_source_fixture() {
    let fixture = fixture();
    assert_eq!(
        fixture["keys"]["draft"].as_str().unwrap(),
        "web-admin.composerDraft.s-1"
    );
    for case in fixture["modelMemory"].as_array().unwrap() {
        let store = store_from_local_storage(case["stored"].as_object().unwrap());
        let session = case["session"].as_str().unwrap();
        let workspace = case["workspace"].as_str().unwrap();
        let got = store
            .remembered_model(
                (!session.is_empty()).then_some(session),
                (!workspace.is_empty()).then_some(workspace),
            )
            .unwrap_or_default();
        assert_eq!(
            got,
            case["expected"].as_str().unwrap(),
            "case {}",
            case["name"]
        );
    }
    for case in fixture["saveModel"].as_array().unwrap() {
        let mut store = store_from_local_storage(case["stored"].as_object().unwrap());
        let session = case["session"].as_str().unwrap();
        let workspace = case["workspace"].as_str().unwrap();
        let picked = case["model"].as_str().unwrap();
        store.set_remembered_model(
            (!session.is_empty()).then_some(session),
            (!workspace.is_empty()).then_some(workspace),
            (!picked.is_empty()).then_some(picked),
        );
        let expected: BTreeMap<String, String> = case["expectedStored"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_string()))
            .collect();
        assert_eq!(storage_snapshot(&store), expected, "case {}", case["name"]);
    }
    for case in fixture["resolveModel"].as_array().unwrap() {
        let models: Vec<Model> = case["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| model(value.as_str().unwrap()))
            .collect();
        let remembered = case["remembered"].as_str().unwrap();
        let remembered = (!remembered.is_empty()).then_some(remembered);
        let expected = case["expected"].as_str().unwrap();
        let got = resolve_remembered_model(&models, remembered).unwrap_or_default();
        assert_eq!(got, expected);
        assert_eq!(
            effective_model_id(&models, remembered).unwrap_or_default(),
            expected
        );
    }
}

#[test]
fn empty_drafts_are_dropped_and_legacy_strings_load_as_text() {
    let fixture = fixture();
    for case in fixture["hasContent"].as_array().unwrap() {
        let value = &case["draft"];
        let expected = case["expected"].as_bool().unwrap();
        if value.is_null() {
            assert!(!has_composer_content(&ComposerDraft::default()));
            continue;
        }
        let blocks_empty = value["blocks"]
            .as_array()
            .is_some_and(|blocks| blocks.is_empty());
        if blocks_empty {
            let draft = ComposerDraft {
                text: value["text"].as_str().unwrap().to_string(),
                tokens: Vec::new(),
            };
            assert_eq!(has_composer_content(&draft), expected);
        }
    }
    // 只有 chip 的草稿也算有内容（源 blocks-only 的那条）。
    let token_draft = ComposerDraft {
        text: "@a.rs".to_string(),
        tokens: vec![file_token("@a.rs", 0, 5, "a.rs", 0, 0)],
    };
    assert!(has_composer_content(&token_draft));

    for case in fixture["save"].as_array().unwrap() {
        let value = &case["draft"];
        let blocks_empty = value["blocks"]
            .as_array()
            .is_some_and(|blocks| blocks.is_empty());
        if !blocks_empty {
            continue;
        }
        let mut store = ComposerStore::default();
        store.put_draft(
            "s-1",
            ComposerDraft {
                text: value["text"].as_str().unwrap().to_string(),
                tokens: Vec::new(),
            },
        );
        let expected = case["stored"].is_string();
        assert_eq!(
            store.drafts.contains_key("s-1"),
            expected,
            "save case {}",
            case["name"]
        );
    }
    let block_only = fixture["save"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "block only")
        .unwrap();
    assert!(block_only["stored"].is_string());
    let mut store = ComposerStore::default();
    store.put_draft("s-1", token_draft.clone());
    assert!(store.drafts.contains_key("s-1"));
    store.put_draft("s-1", ComposerDraft::default());
    assert!(!store.drafts.contains_key("s-1"));

    let legacy = fixture["load"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "legacy text")
        .unwrap();
    let stored = legacy["stored"].as_str().unwrap();
    let expected = legacy["expected"]["text"].as_str().unwrap();
    let store = composer_store_from_json(&json!({ "drafts": { "s-1": stored } }).to_string());
    let draft = store.drafts.get("s-1").expect("legacy draft");
    assert_eq!(draft.text, expected);
    assert!(draft.tokens.is_empty());

    // 源格式的旧引用块（`path:lines` + 围栏）在 Rust 侧保留原文：Rust 的引用
    // 展开格式不同（ADR-190），拆成 chip 会丢掉块里的代码正文（ADR-276）。
    let block_case = fixture["load"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "legacy reference block")
        .unwrap();
    let raw = block_case["stored"].as_str().unwrap();
    let store = composer_store_from_json(&json!({ "drafts": { "s-1": raw } }).to_string());
    assert_eq!(store.drafts["s-1"].text, raw);
    assert!(store.drafts["s-1"].tokens.is_empty());
}

#[test]
fn drafts_roundtrip_with_tokens_through_json_and_disk() {
    let text = "看 @src/a.rs:2-5 和 @shot.png 再 /demo".to_string();
    let file_start = text.find("@src/a.rs:2-5").unwrap();
    let image_start = text.find("@shot.png").unwrap();
    let skill_start = text.find("/demo").unwrap();
    let draft = ComposerDraft {
        text: text.clone(),
        tokens: vec![
            file_token(
                "@src/a.rs:2-5",
                file_start,
                file_start + "@src/a.rs:2-5".len(),
                "src/a.rs",
                2,
                5,
            ),
            ComposerDraftToken {
                id: "image:C:/ws/shot.png".to_string(),
                start: image_start,
                end: image_start + "@shot.png".len(),
                text: "@shot.png".to_string(),
                label: "shot.png".to_string(),
                token: ComposerToken::Image {
                    path: PathBuf::from("C:/ws/shot.png"),
                    display: "shot.png".to_string(),
                },
            },
            ComposerDraftToken {
                id: "skill:demo".to_string(),
                start: skill_start,
                end: skill_start + "/demo".len(),
                text: "/demo".to_string(),
                label: "Demo Skill".to_string(),
                token: ComposerToken::Skill {
                    label: "Demo Skill".to_string(),
                    description: "demo".to_string(),
                },
            },
        ],
    };
    let mut store = ComposerStore::default();
    store.put_draft("s-1", draft.clone());
    let json = composer_store_to_json(&store);
    assert_eq!(composer_store_from_json(&json), store);
    assert_eq!(composer_store_to_json(&store), json, "输出顺序固定");

    let dir = std::env::temp_dir().join(format!("ngy-composer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join(COMPOSER_STATE_FILE);
    store.save_to(&path);
    assert_eq!(ComposerStore::load_from(&path), store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn invalid_tokens_are_dropped_and_text_is_kept() {
    let text = "ab @x cd".to_string();
    let good = file_token("@x", 3, 5, "x", 0, 0);
    let wrong_slice = file_token("@x", 0, 2, "x", 0, 0);
    let out_of_range = file_token("@x", 3, 99, "x", 0, 0);
    let empty_id = ComposerDraftToken {
        id: String::new(),
        ..good.clone()
    };
    let overlap = file_token("@x", 4, 5, "x", 0, 0);
    let cleaned = sanitize_draft(ComposerDraft {
        text: text.clone(),
        tokens: vec![wrong_slice, out_of_range, empty_id, overlap, good.clone()],
    });
    assert_eq!(cleaned.text, text);
    assert_eq!(cleaned.tokens, vec![good]);

    let store = composer_store_from_json(
        &json!({
            "drafts": {
                "s-1": {"text": text, "tokens": [
                    {"id": "file:x#0-0", "start": 3, "end": 5, "text": "@x", "label": "x",
                     "token": {"kind": "file", "display": "x", "path": "C:/ws/x", "from": 0, "to": 0}},
                    {"id": "file:x#0-0", "start": 0, "end": 2, "text": "nope", "label": "x",
                     "token": {"kind": "file", "display": "x", "path": "C:/ws/x", "from": 0, "to": 0}}
                ]},
                "s-2": {"text": "", "tokens": []},
                "s-3": {"other": 1}
            },
            "sessionModels": {"s-1": "m-1", "s-2": ""},
            "workspaceModels": {"w-1": "m-2"}
        })
        .to_string(),
    );
    assert_eq!(store.drafts.len(), 1);
    assert_eq!(store.drafts["s-1"].tokens.len(), 1);
    assert_eq!(store.session_models.len(), 1);
    assert_eq!(store.workspace_models["w-1"], "m-2");
    assert_eq!(
        composer_store_from_json("{not json"),
        ComposerStore::default()
    );
}

#[test]
fn store_file_sits_beside_ui_json() {
    let ui = PathBuf::from("C:/Users/me/AppData/Roaming/ngy-rust-agent/ui.json");
    assert_eq!(
        composer_store_path_for(&ui),
        PathBuf::from("C:/Users/me/AppData/Roaming/ngy-rust-agent/composer.json")
    );
    assert_eq!(COMPOSER_STATE_FILE, "composer.json");
}

#[test]
fn draft_and_model_memory_are_wired_into_the_composer_lifecycle() {
    let selection = include_str!("../shell/selection.rs");
    assert!(selection.contains("self.composer_pre_edit_draft = Some(self.composer_draft(cx));"));
    assert!(selection.contains("self.apply_composer_draft(&edit_draft, window, cx);"));
    assert!(selection.contains("self.save_composer_draft(cx);"));
    assert!(selection.contains("self.sync_composer_for_selection(window, cx);"));
    assert!(selection.contains("self.remember_composer_model(model_id);"));

    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("this.save_composer_draft(cx);"));
    assert!(construct.contains("shell.sync_composer_for_selection(window, cx);"));

    let runtime = include_str!("../pages/tasks/runtime.rs");
    assert!(runtime.contains("self.save_composer_draft(cx);"));
    assert!(runtime.contains("self.composer_pre_edit_draft = None;"));

    let composer = include_str!("../pages/tasks/composer.rs");
    let pickers = include_str!("../pages/tasks/composer_pickers.rs");
    assert!(pickers.contains("this.remember_composer_model(&id);"));
    assert!(composer.contains("resolve_remembered_model(models, picked)"));

    let actions = include_str!("../pages/tasks/actions.rs");
    assert!(actions.contains("self.sync_composer_for_selection(window, cx);"));
    let menu = include_str!("../pages/tasks/session_menu.rs");
    assert!(menu.contains("self.sync_composer_for_selection(window, cx);"));
    let pane = include_str!("../pages/code/agent_pane.rs");
    assert!(pane.contains("self.sync_composer_for_selection(window, cx);"));
}
