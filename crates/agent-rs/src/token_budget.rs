//! Output-token budget for large tool results, from `agent/tools/token_budget.py`.
//!
//! Three stages, in the source's order: an impossible byte lower bound, a
//! guaranteed byte upper bound, and only then an exact tokenizer (see
//! `crate::tokenizers` for the tiktoken / DeepSeek / heuristic backends).

use serde_json::{Value, json};

use crate::tokenizers::{self, TokenCounter};
pub use crate::tokenizers::{MAX_BYTES_PER_TOKEN, MAX_TOKENS_PER_BYTE, estimate_tokens};

pub const DEFAULT_MAX_TOKENS: i64 = 25_000;
pub const MAX_TOKENS_ENV: &str = "TOOL_OUTPUT_MAX_TOKENS";

pub const REASON_TOO_LARGE: &str = "too_large";
pub const REASON_EXACT_EXCEEDED: &str = "exact_exceeded";
pub const REASON_WITHIN_BOUNDS: &str = "within_bounds";
pub const REASON_WITHIN_BYTE_BOUND: &str = "within_byte_bound";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenReport {
    pub ok: bool,
    pub tokens: i64,
    pub max_tokens: i64,
    pub exact: bool,
    pub backend: &'static str,
    pub reason: &'static str,
}

impl TokenReport {
    /// `TokenCheck.to_dict`: field order matches the source dict.
    pub fn to_json(&self) -> Value {
        json!({
            "ok": self.ok,
            "tokens": self.tokens,
            "max_tokens": self.max_tokens,
            "exact": self.exact,
            "backend": self.backend,
            "reason": self.reason,
        })
    }
}

pub fn resolve_max_tokens(configured: i64) -> i64 {
    if configured > 0 {
        return configured;
    }
    std::env::var(MAX_TOKENS_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_MAX_TOKENS)
}

/// Check `text` against the budget without provider/model context (the
/// heuristic / tiktoken default). Prefer [`check_text_for`] when the run knows
/// its provider protocol and model name.
pub fn check_text(text: &str, max_tokens: i64) -> TokenReport {
    check_text_for(text, max_tokens, "", "")
}

pub fn check_text_for(
    text: &str,
    max_tokens: i64,
    provider: &str,
    model: &str,
) -> TokenReport {
    let counter = tokenizers::get_token_counter(provider, model);
    check_text_with_counter(text, max_tokens, &counter)
}

pub fn check_text_with_counter(
    text: &str,
    max_tokens: i64,
    counter: &TokenCounter,
) -> TokenReport {
    let budget = resolve_max_tokens(max_tokens);
    let size = text.len() as i64;
    // Step 1: even the most compact tokenization exceeds the budget.
    if size > budget.saturating_mul(MAX_BYTES_PER_TOKEN) {
        return TokenReport {
            ok: false,
            tokens: (size / MAX_BYTES_PER_TOKEN).max(1),
            max_tokens: budget,
            exact: false,
            backend: "byte-bound",
            reason: REASON_TOO_LARGE,
        };
    }
    // Step 2: even the most pessimistic tokenization stays inside the budget.
    if size.saturating_mul(MAX_TOKENS_PER_BYTE) <= budget {
        return TokenReport {
            ok: true,
            tokens: estimate_tokens(text),
            max_tokens: budget,
            exact: false,
            backend: "byte-bound",
            reason: REASON_WITHIN_BYTE_BOUND,
        };
    }
    // Step 3: ambiguous middle band, count for real.
    let tokens = counter.count(text);
    TokenReport {
        ok: tokens <= budget,
        tokens,
        max_tokens: budget,
        exact: true,
        backend: counter.backend(),
        reason: if tokens <= budget {
            REASON_WITHIN_BOUNDS
        } else {
            REASON_EXACT_EXCEEDED
        },
    }
}
