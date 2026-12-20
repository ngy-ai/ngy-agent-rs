"""Capture the real Python tokenizer / token budget answers.

`agent/tools/tokenizers.py` picks tiktoken for OpenAI-style models, the
HuggingFace DeepSeek tokenizer for anything named deepseek, and the byte
estimate otherwise. `token_budget.py` stages the byte bounds before asking the
counter. Rust now carries real `tiktoken-rs` and `tokenizers` backends, so this
fixture pins the backend choice, the foreign-model penalty and the exact counts
against the real Python modules.

DeepSeek's HuggingFace tokenizer is not cached in this checkout; the generator
points `DEEPSEEK_TOKENIZER_PATH` at an empty temp directory and sets
`DEEPSEEK_TOKENIZER_OFFLINE=1`, which is the source's documented heuristic
fallback (the Rust test covers the loaded-tokenizer path with a synthetic
tokenizer.json).

Run from the Python repository root:

    cd E:\\projects\\ngy-py-agent
    ./.venv/Scripts/python.exe rust/crates/agent-rs/fixtures/gen_token_budget.py
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

offline_dir = tempfile.TemporaryDirectory()
os.environ["DEEPSEEK_TOKENIZER_PATH"] = offline_dir.name
os.environ["DEEPSEEK_TOKENIZER_OFFLINE"] = "1"

from agent.tools import token_budget, tokenizers  # noqa: E402


TEXTS = [
    "",
    "hello",
    "hello world",
    "The quick brown fox jumps over the lazy dog.",
    "第一行：中文\n第二行：测试，标点！",
    '{"tool": "read_file", "arguments": {"path": "src/main.rs", "line": 12}}',
    "def add(a, b):\n    return a + b\n\nprint(add(1, 2))\n",
    "😀🚀 mixed emoji and 中文 and ASCII",
    "word " * 60,
]

PAIRS = [
    ("openai", "gpt-4o"),
    ("openai", "gpt-4"),
    ("openai", "gpt-3.5-turbo"),
    ("openai", "gpt-4.1"),
    ("openai", "o3-mini"),
    ("openai", "unknown-model"),
    ("openai", ""),
    ("anthropic", "claude-sonnet-4"),
    ("deepseek", "deepseek-chat"),
    ("openai", "deepseek-v4-pro"),
]

counters = []
for provider, model in PAIRS:
    counter = tokenizers.TokenCounter(provider=provider, model=model)
    counters.append(
        {
            "provider": provider,
            "model": model,
            "backend": counter.backend,
            "appliesPenalty": counter.applies_penalty,
            "counts": [counter.count(text) for text in TEXTS],
        }
    )

def check_case(name: str, text: str, max_tokens: int, provider: str, model: str) -> dict:
    counter = tokenizers.TokenCounter(provider=provider, model=model)
    report = token_budget.check_text(
        text, max_tokens, provider=provider, model=model, counter=counter
    )
    return {
        "name": name,
        "text": text,
        "maxTokens": max_tokens,
        "provider": provider,
        "model": model,
        "expected": report.to_dict(),
    }


CHECKS = [
    check_case("too_large", "hello world", 1, "openai", "gpt-4o"),
    check_case("within_byte_bound", "hello", 100, "openai", "gpt-4o"),
    check_case(
        "exact_tiktoken_within",
        "第一行：中文\n第二行：测试，标点！",
        20,
        "openai",
        "gpt-4o",
    ),
    check_case(
        "exact_tiktoken_exceeded",
        "第一行：中文\n第二行：测试，标点！",
        13,
        "openai",
        "gpt-4o",
    ),
    check_case(
        "exact_heuristic_deepseek",
        "第一行：中文\n第二行：测试，标点！",
        17,
        "deepseek",
        "deepseek-chat",
    ),
    check_case("empty_text", "", 10, "openai", "gpt-4o"),
    check_case("default_budget", "hello", 0, "openai", "gpt-4o"),
]

payload = {
    "texts": TEXTS,
    "isDeepseek": [
        {"provider": provider, "model": model, "expected": tokenizers.is_deepseek(provider, model)}
        for provider, model in [
            ("openai", "gpt-4o"),
            ("deepseek", "deepseek-chat"),
            ("openai", "deepseek-v4-pro"),
            ("DeepSeek", "chat"),
            ("anthropic", "claude"),
        ]
    ],
    "estimate": [
        {"text": text, "expected": tokenizers.estimate_tokens(text)} for text in TEXTS
    ],
    "counters": counters,
    "checks": CHECKS,
    "resolveMaxTokens": [
        {"configured": 0, "expected": token_budget.resolve_max_tokens(0)},
        {"configured": 100, "expected": token_budget.resolve_max_tokens(100)},
        {"configured": -5, "expected": token_budget.resolve_max_tokens(-5)},
    ],
}

out = HERE / "token_budget.json"
out.write_text(json.dumps(payload, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
offline_dir.cleanup()
print("wrote token_budget.json")
