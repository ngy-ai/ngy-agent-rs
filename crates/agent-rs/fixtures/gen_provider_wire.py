"""Capture the Anthropic wire format and per-protocol tool schema shapes.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_provider_wire.py

Every value comes from the real Python source: `ToolRegistry.get_tool_schemas`,
the Anthropic payload/schema translation functions, `_read_once` and the event
translator. The Anthropic SDK is not installed in the venv, so the adapter is
constructed with a stub `anthropic` module at the import boundary (the same shape
a fake client would have). Nothing leaves the machine.
"""

from __future__ import annotations

import json
import os
import re
import sys
import types
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.agent_loop.model_turn import _read_once  # noqa: E402
from agent.provider import ProviderConfig  # noqa: E402
from agent.provider.anthropic import (  # noqa: E402
    AnthropicProvider,
    anthropic_event_deltas,
    anthropic_usage,
    normalize_tool_choice,
)
from agent.provider.anthropic_compatible import AnthropicOllamaProvider  # noqa: E402
from agent.provider.factory import build_provider  # noqa: E402
from agent.tools.registry import ToolRegistry  # noqa: E402

IMPLEMENTED = [
    "todo_write",
    "memory_search",
    "memory_save",
    "task_create",
    "task_update",
    "task_list",
    "task_get",
    "task_claim",
    "task_complete",
    "subagent",
    "workflow",
    "team_spawn",
    "team_send",
    "team_status",
    "team_shutdown",
    "code_interpreter",
    "glob",
    "grep",
    "web_search",
    "web_fetch",
    "web_browser",
    "vault_http",
    "read_file",
    "edit_file",
    "write_file",
    "delete_file",
    "exec_command",
    "write_stdin",
    "computer_observe",
    "computer_control",
    "ask_user_question",
    "skill_create",
]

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


TOOLS_ANTHROPIC = [
    {
        "name": "read_file",
        "description": "Read a file",
        "input_schema": {"type": "object", "properties": {"file_path": {"type": "string"}}},
    }
]


def schema_cases():
    registry = ToolRegistry(enabled_tools=IMPLEMENTED)
    return {
        key: registry.get_tool_schemas(key)
        for key in ("anthropic", "anthropic_compatible", "gemini", "bedrock")
    }


def anthropic_message_cases():
    rows = []
    for label, messages in (
        ("full_conversation", _messages()),
        ("edge_values", _edge_messages()),
    ):
        system, converted = AnthropicProvider._to_anthropic_messages(None, messages)
        rows.append(
            {
                "label": label,
                "messages": messages,
                "expected": {"system": system, "messages": converted},
            }
        )
    return rows


def _anthropic_instance(protocol, base_url=None):
    provider = object.__new__(AnthropicProvider)
    provider.config = _config(protocol, base_url=base_url)
    return provider


def _compatible_instance(base_url):
    provider = object.__new__(AnthropicOllamaProvider)
    provider.config = _config("anthropic_compatible", base_url=base_url)
    return provider


def anthropic_payload_cases():
    cases = [
        (
            "minimal_anthropic",
            _anthropic_instance("anthropic"),
            _edge_messages(),
            None,
            {},
        ),
        (
            "full_anthropic",
            _anthropic_instance("anthropic"),
            _messages(),
            TOOLS_ANTHROPIC,
            {"tool_choice": "auto", "max_tokens": 2048},
        ),
        (
            "required_choice",
            _anthropic_instance("anthropic"),
            [{"role": "user", "content": "hi"}],
            TOOLS_ANTHROPIC,
            {"tool_choice": "required", "max_tokens": 512},
        ),
        (
            "compatible_defaults",
            _compatible_instance(None),
            [{"role": "user", "content": "hi"}],
            [],
            {},
        ),
        (
            "compatible_full",
            _compatible_instance(None),
            _messages(),
            TOOLS_ANTHROPIC,
            {"tool_choice": "none", "max_tokens": 300},
        ),
    ]
    out = []
    for label, provider, messages, tools, kwargs in cases:
        expected = provider.build_request_payload(
            messages, tools=tools, **kwargs
        )
        out.append(
            {
                "label": label,
                "provider": provider.config.provider_protocol,
                "messages": messages,
                "tools": tools,
                "kwargs": kwargs,
                "expected": expected,
            }
        )
    return out


def anthropic_event_cases():
    events = [
        {"type": "message_start", "message": {"usage": {"input_tokens": 11, "output_tokens": 0}}},
        {
            "type": "content_block_start",
            "index": 1,
            "content_block": {"type": "tool_use", "id": "toolu_1", "name": "read_file"},
        },
        {
            "type": "content_block_start",
            "index": 0,
            "content_block": {"type": "text", "text": ""},
        },
        {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "hello"}},
        {
            "type": "content_block_delta",
            "index": 0,
            "delta": {"type": "thinking_delta", "thinking": "hmm"},
        },
        {
            "type": "content_block_delta",
            "index": 1,
            "delta": {"type": "input_json_delta", "partial_json": '{"file_path": "a.txt"}'},
        },
        {
            "type": "message_delta",
            "delta": {"stop_reason": "tool_use"},
            "usage": {"input_tokens": 12, "output_tokens": 7},
        },
        {"type": "message_delta", "delta": {"stop_reason": None}, "usage": {"input_tokens": 0}},
        {"type": "ping"},
    ]
    return [
        {
            "event": event,
            "deltas": [delta.__dict__ for delta in anthropic_event_deltas(event)],
        }
        for event in events
    ]


def tool_choice_cases():
    values = [None, "auto", "NONE", "required", "any", "weird", " AUTO ", {"type": "tool", "name": "x"}, 3]
    return [{"input": value, "expected": normalize_tool_choice(value)} for value in values]


def usage_cases():
    return [
        {"input": value, "expected": anthropic_usage(value)}
        for value in (
            None,
            {"input_tokens": 0, "output_tokens": 0},
            {"input_tokens": 5, "output_tokens": 3},
            {"input_tokens": 11},
        )
    ]


class _FakeMessages:
    def __init__(self, responses):
        self.responses = list(responses)
        self.calls = []

    def create(self, **params):
        self.calls.append(params)
        return self.responses.pop(0) if len(self.responses) > 1 else self.responses[0]


class _FakeAnthropicClient:
    def __init__(self, responses):
        self.messages = _FakeMessages(responses)


def _stub_anthropic(responses):
    module = types.ModuleType("anthropic")

    def client(api_key):
        built = _FakeAnthropicClient(responses)
        built.api_key = api_key
        return built

    module.Anthropic = client
    return module


def _block(kind, **fields):
    return SimpleNamespace(type=kind, **fields)


def anthropic_response_cases():
    cases = [
        (
            "text_thinking_tool",
            [
                _block("text", text="hello"),
                _block("tool_use", id="call_1", name="read_file", input={"file_path": "a.txt"}),
                _block("thinking", thinking="hmm"),
            ],
            SimpleNamespace(input_tokens=11, output_tokens=7),
        ),
        (
            "multiple_text_blocks",
            [_block("text", text="a"), _block("text", text="b")],
            SimpleNamespace(input_tokens=0, output_tokens=0),
        ),
        ("empty", [], None),
        (
            "tool_string_input",
            [_block("tool_use", id="call_2", name="glob", input='{"pattern": "*.rs"}')],
            None,
        ),
    ]
    out = []
    for label, blocks, usage in cases:
        response = SimpleNamespace(content=blocks, usage=usage)
        with patch.dict(sys.modules, {"anthropic": _stub_anthropic([response])}):
            provider = build_provider(
                "anthropic",
                _config("anthropic", model="claude-x", api_key="k", base_url="https://api.anthropic.com"),
            )
            payload = {
                "messages": [{"role": "user", "content": "hi"}],
                "tools": TOOLS_ANTHROPIC,
                "tool_choice": "auto",
                "max_tokens": 2048,
            }
            turn = _read_once(provider, payload)
            request = provider._client.messages.calls[-1]
        out.append(
            {
                "label": label,
                "response_payload": {
                    "content": [vars(block) for block in blocks],
                    "usage": vars(usage) if usage is not None else None,
                },
                "config": {
                    "provider_protocol": "anthropic",
                    "model": "claude-x",
                    "api_key": "k",
                    "base_url": "https://api.anthropic.com",
                },
                "messages": payload["messages"],
                "tools": payload["tools"],
                "kwargs": {"tool_choice": "auto", "max_tokens": 2048},
                "request": request,
                "expected": {
                    "message": _mask_uuids(turn.message),
                    "finish_reason": turn.finish_reason,
                    "raw_response": _mask_uuids(turn.raw_response),
                },
            }
        )
    return out


def _sse_lines(events, malformed=True):
    lines = []
    for event in events:
        lines.append("event: " + str(event.get("type", "")))
        lines.append("data: " + json.dumps(event, ensure_ascii=False))
        lines.append("")
    if malformed:
        lines.append("data: {oops")
    lines.append("data: [DONE]")
    lines.append("")
    return lines


class _FakeStreamResponse:
    def __init__(self, lines, status_code=200, text=""):
        self.lines = lines
        self.status_code = status_code
        self.text = text

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False

    def iter_lines(self, decode_unicode=True):
        yield from self.lines


STREAM_EVENTS = [
    {"type": "message_start", "message": {"usage": {"input_tokens": 11, "output_tokens": 0}}},
    {
        "type": "content_block_start",
        "index": 1,
        "content_block": {"type": "tool_use", "id": "toolu_1", "name": "read_file"},
    },
    {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "hello"}},
    {
        "type": "content_block_delta",
        "index": 0,
        "delta": {"type": "thinking_delta", "thinking": "hmm"},
    },
    {
        "type": "content_block_delta",
        "index": 1,
        "delta": {"type": "input_json_delta", "partial_json": '{"file_path": "a.txt"}'},
    },
    {
        "type": "message_delta",
        "delta": {"stop_reason": "tool_use"},
        "usage": {"input_tokens": 12, "output_tokens": 7},
    },
]


def anthropic_stream_cases():
    out = []
    captured = {}

    def fake_post(url, json=None, **kwargs):
        captured.update({"url": url, "json": json, "headers": kwargs.get("headers")})
        return _FakeStreamResponse(_sse_lines(STREAM_EVENTS))

    provider = build_provider(
        "anthropic_compatible",
        _config("anthropic_compatible", model="m", api_key="key", base_url="http://localhost:11434"),
    )
    with patch("requests.post", side_effect=fake_post):
        deltas = list(
            provider.stream_chat_completion(
                messages=[{"role": "user", "content": "hi"}],
                tools=TOOLS_ANTHROPIC,
                tool_choice="auto",
                max_tokens=2048,
            )
        )
    out.append(
        {
            "label": "compatible_stream",
            "provider": "anthropic_compatible",
            "messages": [{"role": "user", "content": "hi"}],
            "tools": TOOLS_ANTHROPIC,
            "kwargs": {"tool_choice": "auto", "max_tokens": 2048},
            "sse": _sse_lines(STREAM_EVENTS),
            "request": captured,
            "expected": [delta.__dict__ for delta in deltas],
        }
    )

    events = [dict(event) for event in STREAM_EVENTS]
    with patch.dict(sys.modules, {"anthropic": _stub_anthropic([events])}):
        sdk_provider = build_provider(
            "anthropic",
            _config("anthropic", model="claude-x", api_key="k", base_url="https://api.anthropic.com"),
        )
        sdk_deltas = list(
            sdk_provider.stream_chat_completion(
                messages=[{"role": "user", "content": "hi"}],
                tools=TOOLS_ANTHROPIC,
                tool_choice="auto",
                max_tokens=2048,
            )
        )
        sdk_request = sdk_provider._client.messages.calls[-1]
    out.append(
        {
            "label": "sdk_stream",
            "provider": "anthropic",
            "messages": [{"role": "user", "content": "hi"}],
            "tools": TOOLS_ANTHROPIC,
            "kwargs": {"tool_choice": "auto", "max_tokens": 2048},
            "sse": _sse_lines(STREAM_EVENTS),
            "request": sdk_request,
            "expected": [delta.__dict__ for delta in sdk_deltas],
        }
    )
    return out


def anthropic_compatible_response_cases():
    captured = {}
    response_payload = {
        "content": [
            {"type": "text", "text": "hi"},
            {"type": "tool_use", "id": "call_1", "name": "read_file", "input": {"file_path": "a.txt"}},
            {"type": "thinking", "thinking": "hm"},
        ],
        "usage": {"input_tokens": 3, "output_tokens": 4},
    }

    class FakeResponse:
        status_code = 200
        text = ""

        def json(self):
            return response_payload

    def fake_post(url, json=None, **kwargs):
        captured.update({"url": url, "json": json, "headers": kwargs.get("headers")})
        return FakeResponse()

    provider = build_provider(
        "anthropic_compatible",
        _config("anthropic_compatible", model="m", api_key="key", base_url="http://localhost:11434"),
    )
    with patch("requests.post", side_effect=fake_post):
        turn = _read_once(
            provider,
            {
                "messages": [{"role": "user", "content": "hi"}],
                "tools": TOOLS_ANTHROPIC,
                "tool_choice": "auto",
                "max_tokens": 2048,
            },
        )
    return [
        {
            "label": "compatible_one_shot",
            "config": {
                "provider_protocol": "anthropic_compatible",
                "model": "m",
                "api_key": "key",
                "base_url": "http://localhost:11434",
            },
            "messages": [{"role": "user", "content": "hi"}],
            "tools": TOOLS_ANTHROPIC,
            "kwargs": {"tool_choice": "auto", "max_tokens": 2048},
            "request": captured,
            "response_payload": response_payload,
            "expected": {
                "message": _mask_uuids(turn.message),
                "finish_reason": turn.finish_reason,
                "raw_response": _mask_uuids(turn.raw_response),
            },
        }
    ]


def main() -> None:
    payload = {
        "_source": "agent/provider/anthropic*.py, agent/tools/registry.py",
        "schemas": schema_cases(),
        "anthropic_messages": anthropic_message_cases(),
        "anthropic_payloads": anthropic_payload_cases(),
        "anthropic_events": anthropic_event_cases(),
        "tool_choice_cases": tool_choice_cases(),
        "usage_cases": usage_cases(),
        "anthropic_responses": anthropic_response_cases(),
        "anthropic_streams": anthropic_stream_cases(),
        "anthropic_compatible_responses": anthropic_compatible_response_cases(),
    }
    text = json.dumps(payload, ensure_ascii=False, indent=1)
    (HERE / "provider_wire.json").write_text(text, encoding="utf-8")
    print("wrote provider_wire.json", len(text), "bytes")


if __name__ == "__main__":
    main()
