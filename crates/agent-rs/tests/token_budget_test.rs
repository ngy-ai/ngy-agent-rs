//! Tokenizer backends and the three-stage budget check, replayed from
//! `fixtures/token_budget.json` (`fixtures/gen_token_budget.py`, which runs
//! the real Python `TokenCounter` and `check_text`).

use std::path::PathBuf;

use agent_rs::token_budget::{check_text_with_counter, resolve_max_tokens};
use agent_rs::tokenizers::{estimate_tokens, is_deepseek, TokenCounter};
use serde_json::Value;

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/token_budget.json");
    let text = std::fs::read_to_string(&path).expect("token_budget.json");
    serde_json::from_str(&text).expect("fixture is JSON")
}

struct EnvGuard {
    path: Option<std::ffi::OsString>,
    offline: Option<std::ffi::OsString>,
}

impl EnvGuard {
    fn set(path: &std::path::Path) -> Self {
        let previous = Self {
            path: std::env::var_os("DEEPSEEK_TOKENIZER_PATH"),
            offline: std::env::var_os("DEEPSEEK_TOKENIZER_OFFLINE"),
        };
        unsafe {
            std::env::set_var("DEEPSEEK_TOKENIZER_PATH", path);
            std::env::set_var("DEEPSEEK_TOKENIZER_OFFLINE", "1");
        }
        previous
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        unsafe {
            match &self.path {
                Some(value) => std::env::set_var("DEEPSEEK_TOKENIZER_PATH", value),
                None => std::env::remove_var("DEEPSEEK_TOKENIZER_PATH"),
            }
            match &self.offline {
                Some(value) => std::env::set_var("DEEPSEEK_TOKENIZER_OFFLINE", value),
                None => std::env::remove_var("DEEPSEEK_TOKENIZER_OFFLINE"),
            }
        }
    }
}

#[test]
fn tokenizer_backends_and_budget_match_the_source_fixture() {
    let fixture = fixture();
    // The Python fixture ran with DeepSeek pointed at an empty directory in
    // offline mode (the documented heuristic fallback).
    let offline = tempfile::tempdir().unwrap();
    let _guard = EnvGuard::set(offline.path());

    for case in fixture["isDeepseek"].as_array().unwrap() {
        let provider = case["provider"].as_str().unwrap();
        let model = case["model"].as_str().unwrap();
        assert_eq!(
            is_deepseek(provider, model),
            case["expected"].as_bool().unwrap(),
            "{provider}/{model}"
        );
    }

    for case in fixture["estimate"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        assert_eq!(
            estimate_tokens(text),
            case["expected"].as_i64().unwrap(),
            "estimate {text:?}"
        );
    }

    let texts: Vec<&str> = fixture["texts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    for case in fixture["counters"].as_array().unwrap() {
        let provider = case["provider"].as_str().unwrap();
        let model = case["model"].as_str().unwrap();
        let counter = TokenCounter::new(provider, model);
        assert_eq!(
            counter.backend(),
            case["backend"].as_str().unwrap(),
            "{provider}/{model} backend"
        );
        assert_eq!(
            counter.applies_penalty(),
            case["appliesPenalty"].as_bool().unwrap(),
            "{provider}/{model} penalty"
        );
        let expected = case["counts"].as_array().unwrap();
        for (text, expected) in texts.iter().zip(expected) {
            assert_eq!(
                counter.count(text),
                expected.as_i64().unwrap(),
                "{provider}/{model} count {text:?}"
            );
        }
    }

    for case in fixture["checks"].as_array().unwrap() {
        let provider = case["provider"].as_str().unwrap();
        let model = case["model"].as_str().unwrap();
        let counter = TokenCounter::new(provider, model);
        let report = check_text_with_counter(
            case["text"].as_str().unwrap(),
            case["maxTokens"].as_i64().unwrap(),
            &counter,
        );
        assert_eq!(
            report.to_json(),
            case["expected"],
            "check case {}",
            case["name"]
        );
    }

    for case in fixture["resolveMaxTokens"].as_array().unwrap() {
        assert_eq!(
            resolve_max_tokens(case["configured"].as_i64().unwrap()),
            case["expected"].as_i64().unwrap()
        );
    }
}
