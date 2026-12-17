"""Capture Gemini's generateContent translation and answers from the source.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_provider_gemini.py

The payload and `contents` translation call the real `GeminiProvider` methods;
the one-shot answer runs the loop's `_read_once` with `requests.post` patched at
the transport edge. Nothing leaves the machine.
"""

from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.agent_loop.model_turn import _read_once  # noqa: E402
from agent.provider import ProviderConfig  # noqa: E402
from agent.provider.gemini import GeminiProvider  # noqa: E402

UUID_RE = re.compile(
    r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"
)


def _mask_uuids(value):
    if isinstance(value, str):
        return "<uuid>" if UUID_RE.match(value) else value
    if isinstance(value, dict):
        return {key: _mask_uuids(item) for key, item in value.items()}
    if isinstance(value, list):
        return [_mask_uuids(item) for item in value]
    return value


def _config(protocol, *, model="model-x", api_key="key", base_url=None):
    return ProviderConfig(
        provider_protocol=protocol,
        model=model,
        api_key=api_key,
        base_url=base_url,
    )


def _messages():
    return [
        {"role": "system", "content": "You are helpful."},
        {"role": "system", "content": "Second rule."},
        {"role": "user", "content": "hi"},
        {
            "role": "assistant",
            "content": "calling",
            "tool_calls": [
                {
                    "id": "call_1",
                    "type": "function",
                    "function": {
                        "name": "read_file",
                        "arguments": '{"file_path": "a.txt"}',
                    },
                },
                {
                    "id": "call_2",
                    "type": "function",
                    "function": {"name": "glob", "arguments": {"pattern": "*.rs"}},
                },
            ],
        },
        {"role": "assistant", "content": "plain"},
        {"role": "tool", "tool_call_id": "call_1", "name": "read_file", "content": "file text"},
        {"role": "tool", "name": "read_file", "content": "no id"},
        {"role": "tool", "content": "no name"},
        {"role": "user", "content": [{"type": "text", "text": "array content"}]},
        {"role": "developer", "content": "ignored role"},
    ]


def _edge_messages():
    return [
        {"role": "system", "content": ""},
        {"role": "user", "content": ""},
        {
            "role": "assistant",
            "content": "",
            "tool_calls": [
                {"id": "", "function": {"name": "glob", "arguments": "not json"}},
                {"function": {"name": "", "arguments": "{}"}},
                {"id": 7, "function": {"name": "grep", "arguments": ["a", "b"]}},
            ],
        },
        {
            "role": "tool",
            "tool_call_id": "call_9",
            "name": "grep",
            "content": '{"matches": 2}',
        },
        {"role": "tool", "tool_call_id": "call_10", "content": "text not json"},
        {"role": "assistant", "content": "only text"},
    ]


TOOLS_GEMINI = [
    {
        "name": "read_file",
        "description": "Read a file",
        "parameters": {"type": "object", "properties": {"file_path": {"type": "string"}}},
    }
]


def gemini_message_cases():
    rows = []
    for label, messages in (
        ("full_conversation", _messages()),
        ("edge_values", _edge_messages()),
    ):
        rows.append(
            {
                "label": label,
                "messages": messages,
                "expected": GeminiProvider._to_gemini_contents(None, messages),
            }
        )
    return rows


def gemini_payload_cases():
    cases = [
        ("minimal", [{"role": "user", "content": "hi"}], None, {}),
        ("no_user_content", [], None, {}),
        (
            "full",
            _messages(),
            TOOLS_GEMINI,
            {"tool_choice": "auto", "max_tokens": 2048},
        ),
        (
            "empty_tools",
            [{"role": "user", "content": "hi"}],
            [],
            {"tool_choice": "auto"},
        ),
    ]
    provider = object.__new__(GeminiProvider)
    provider.config = _config("gemini")
    out = []
    for label, messages, tools, kwargs in cases:
        out.append(
            {
                "label": label,
                "messages": messages,
                "tools": tools,
                "kwargs": kwargs,
                "expected": provider.build_request_payload(
                    messages, tools=tools, **kwargs
                ),
            }
        )
    return out


class _FakeHttpResponse:
    def __init__(self, status_code=200, payload=None, text=""):
        self.status_code = status_code
        self.payload = payload
        self.text = text

    def json(self):
        return self.payload


def gemini_response_cases():
    cases = [
        (
            "text_thinking_tool",
            {
                "candidates": [
                    {
                        "content": {
                            "parts": [
                                {"text": "hello"},
                                {"text": "thinking...", "thought": True},
                                {
                                    "functionCall": {
                                        "name": "read_file",
                                        "args": {"file_path": "a.txt"},
                                    }
                                },
                                {"functionCall": {"name": "glob"}},
                            ]
                        }
                    }
                ],
                "usageMetadata": {
                    "promptTokenCount": 3,
                    "candidatesTokenCount": 4,
                    "totalTokenCount": 7,
                },
            },
        ),
        ("no_candidates", {"candidates": []}),
        (
            "empty_content",
            {"candidates": [{"content": {}}], "usageMetadata": {}},
        ),
    ]
    provider = object.__new__(GeminiProvider)
    provider.config = _config("gemini", model="gemini-x", api_key="k", base_url=None)
    out = []
    for label, response_payload in cases:
        captured = {}

        def fake_post(url, json=None, timeout=None, **kwargs):
            captured.update({"url": url, "json": json, "timeout": timeout})
            return _FakeHttpResponse(200, response_payload)

        with patch("requests.post", side_effect=fake_post):
            turn = _read_once(
                provider,
                {
                    "messages": [
                        {"role": "system", "content": "sys"},
                        {"role": "user", "content": "hi"},
                    ],
                    "tools": TOOLS_GEMINI,
                    "tool_choice": "auto",
                    "max_tokens": 2048,
                },
            )
        out.append(
            {
                "label": label,
                "config": {
                    "provider_protocol": "gemini",
                    "model": "gemini-x",
                    "api_key": "k",
                    "base_url": None,
                },
                "messages": [
                    {"role": "system", "content": "sys"},
                    {"role": "user", "content": "hi"},
                ],
                "tools": TOOLS_GEMINI,
                "kwargs": {"tool_choice": "auto", "max_tokens": 2048},
                "request": captured,
                "response_payload": response_payload,
                "expected": {
                    "message": _mask_uuids(turn.message),
                    "finish_reason": turn.finish_reason,
                    "raw_response": _mask_uuids(turn.raw_response),
                },
            }
        )
    return out


def main() -> None:
    payload = {
        "_source": "agent/provider/gemini.py",
        "gemini_messages": gemini_message_cases(),
        "gemini_payloads": gemini_payload_cases(),
        "gemini_responses": gemini_response_cases(),
    }
    text = json.dumps(payload, ensure_ascii=False, indent=1)
    (HERE / "provider_gemini.json").write_text(text, encoding="utf-8")
    print("wrote provider_gemini.json", len(text), "bytes")


if __name__ == "__main__":
    main()
