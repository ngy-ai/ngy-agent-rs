//! Output-token budget for large tool results, from `agent/tools/token_budget.py`.
//!
//! The source checks in three stages: an impossible byte lower bound, a guaranteed
//! byte upper bound, and only then an exact tokenizer. This slice keeps the first
//! two bounds and the documented UTF-8 byte estimate (`ceil(bytes / 3)`) in the
//! middle band instead of loading `tiktoken` or a HuggingFace tokenizer (ADR-100's
//! existing deviation for `read_file`).

pub const DEFAULT_MAX_TOKENS: i64 = 25_000;
pub const MAX_TOKENS_ENV: &str = "TOOL_OUTPUT_MAX_TOKENS";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenReport {
    pub ok: bool,
    pub tokens: i64,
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

pub fn estimate_tokens(text: &str) -> i64 {
    if text.is_empty() {
        return 0;
    }
    text.len().div_ceil(3) as i64
}

pub fn check_text(text: &str, max_tokens: i64) -> TokenReport {
    let budget = resolve_max_tokens(max_tokens);
    let size = text.len() as i64;
    if size > budget * 4 {
        return TokenReport {
            ok: false,
            tokens: (size / 4).max(1),
        };
    }
    let tokens = estimate_tokens(text);
    if size * 4 <= budget {
        return TokenReport { ok: true, tokens };
    }
    TokenReport {
        ok: tokens <= budget,
        tokens,
    }
}
