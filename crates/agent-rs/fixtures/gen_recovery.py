"""Capture crash-recovery decisions, naming helpers and memory extraction from
the real Python source.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_recovery.py

Every expected value comes from calling the source modules:
`task_recovery.transcript.build_resume_plan`, `agent.runtime.naming._summarize`
and `agent.runtime.memory_extract.{parse_candidates, save_candidates,
extract_memories}`. No database is touched; the memory store is the real
`InMemoryMemoryStore` behind `MemoryBook`.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
from types import SimpleNamespace

REPO_ROOT = Path(__file__).resolve().parents[4]
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

import agent.runtime.memory_extract as memory_extract
import agent.runtime.naming as naming
from agent.tools.memory_notes import parse_record
from agent.tools.memory_store import InMemoryMemoryStore, MemoryBook
from task_recovery.transcript import build_resume_plan

SYSTEM = {"role": "system", "content": "you are an agent"}
QUERY = {"role": "user", "content": "rename the file"}


def event(category: str, title: str, data: dict) -> dict:
    return {
        "event_id": f"{category}-{title}-{data.get('step', 0)}",
        "task_id": "task-1",
        "category": category,
        "title": title,
        "source": "agent",
        "data": data,
        "collapsed": True,
    }


def starting(max_steps: int = 8, initial_messages=None) -> dict:
    data = {"max_steps": max_steps, "query": QUERY["content"]}
    if initial_messages is not None:
        data["initial_messages"] = initial_messages
    return event("debug", "Starting ReAct loop", data)


def request(step: int, messages: list, provider: str = "openai-compatible") -> dict:
    return event(
        "llm_request",
        f"LLM request Step {step}",
        {"step": step, "provider": provider, "raw_request": {"model": "m", "messages": messages}},
    )


def response(step: int, message: dict) -> dict:
    return event(
        "llm_response",
        f"LLM response Step {step}",
        {
            "step": step,
            "content": message.get("content", ""),
            "raw_response": {
                "object": "chat.completion",
                "choices": [{"index": 0, "message": message, "finish_reason": "stop"}],
            },
        },
    )


def tool_result(step: int, name: str, call_id: str, result: str) -> dict:
    return event(
        "tool_result",
        f"Tool result: {name}",
        {"step": step, "name": name, "tool_call_id": call_id, "result": result},
    )


def call_message(call_id: str, name: str, arguments: str = "{}") -> dict:
    return {
        "role": "assistant",
        "content": "",
        "tool_calls": [
            {
                "id": call_id,
                "type": "function",
                "function": {"name": name, "arguments": arguments},
            }
        ],
    }


def recovery_cases() -> list[dict]:
    cases = []

    def add(name, events, default_max_steps=8, provider=None):
        plan = build_resume_plan(
            events,
            QUERY["content"],
            default_max_steps=default_max_steps,
            provider=provider,
        )
        expected = None
        if plan is not None:
            expected = {
                **plan.to_payload(),
                "status": plan.status.value if plan.status is not None else None,
                "result": plan.result,
                "messages": plan.messages,
            }
        cases.append(
            {
                "name": name,
                "events": events,
                "default_max_steps": default_max_steps,
                "provider": provider,
                "expected": expected,
            }
        )

    add("no_request_restarts", [starting()])
    add(
        "request_without_response",
        [starting(initial_messages=[SYSTEM, QUERY]), request(1, [SYSTEM, QUERY])],
    )
    add(
        "recorded_result_reused",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            request(1, [SYSTEM, QUERY]),
            response(1, call_message("call-1", "edit_file")),
            tool_result(1, "edit_file", "call-1", "file renamed"),
        ],
    )
    add(
        "unresolved_call_not_replayed",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            request(1, [SYSTEM, QUERY]),
            response(1, call_message("call-1", "exec_command")),
        ],
    )
    add(
        "final_answer_settles",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            request(1, [SYSTEM, QUERY]),
            response(1, {"role": "assistant", "content": "done, file renamed"}),
        ],
    )
    add(
        "terminal_success",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            request(1, [SYSTEM, QUERY]),
            response(1, {"role": "assistant", "content": "all done"}),
            event("debug", "Task finished", {"result": "all done"}),
        ],
    )
    add(
        "terminal_failed",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            event("debug", "Task failed", {"error": "provider exploded"}),
        ],
    )
    add(
        "terminal_stopped",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            event("debug", "Task stopped", {"result": "Task stopped by user."}),
        ],
    )
    add(
        "terminal_limit",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            event("error", "Reached maximum step limit", {"reason": "x"}),
        ],
    )
    add(
        "recovery_gave_up",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            event("error", "Task recovery gave up", {"status": "failed", "reason": "x"}),
        ],
    )
    second_messages = [
        SYSTEM,
        QUERY,
        call_message("call-1", "read_file"),
        {
            "role": "tool",
            "tool_call_id": "call-1",
            "name": "read_file",
            "content": "v1",
        },
    ]
    add(
        "last_request_baseline",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            request(1, [SYSTEM, QUERY]),
            response(1, call_message("call-1", "read_file")),
            tool_result(1, "read_file", "call-1", "v1"),
            request(2, second_messages),
        ],
    )
    add(
        "rewriting_adapter_fallback",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            request(1, [SYSTEM, QUERY], provider="anthropic"),
            response(1, call_message("call-1", "read_file")),
            tool_result(1, "read_file", "call-1", "v1"),
        ],
    )
    add(
        "legacy_without_starting_point",
        [request(1, [QUERY], provider="anthropic")],
    )
    add(
        "unknown_call_id_recovered",
        [
            starting(initial_messages=[SYSTEM, QUERY]),
            request(1, [SYSTEM, QUERY]),
            response(
                1,
                {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [
                        {"function": {"name": "read_file", "arguments": "{}"}}
                    ],
                },
            ),
        ],
    )
    exhausted = [SYSTEM, QUERY]
    add(
        "exhausted_step_budget",
        [
            starting(max_steps=2, initial_messages=exhausted),
            request(1, exhausted),
            response(1, call_message("call-1", "read_file")),
            tool_result(1, "read_file", "call-1", "contents"),
            request(2, exhausted),
            response(2, call_message("call-2", "read_file")),
            tool_result(2, "read_file", "call-2", "contents"),
        ],
    )
    return cases


class _FakeResponse:
    def __init__(self, content):
        self.choices = [SimpleNamespace(message={"content": content})]


class _FakeProvider:
    def __init__(self, content=None, error=None):
        self.content = content
        self.error = error
        self.calls = []

    def chat_completion(self, messages, **kwargs):
        self.calls.append({"messages": messages, "kwargs": kwargs})
        if self.error is not None:
            raise self.error
        return _FakeResponse(self.content)


def naming_cases() -> dict:
    fallbacks = [
        {
            "query": "  fix   the   parser  ",
            "collapsed": naming._collapsed("  fix   the   parser  "),
            "task_name": naming._fallback_task_name("  fix   the   parser  "),
            "session_title": naming._fallback_session_title("  fix   the   parser  "),
        },
        {
            "query": "长" * 80,
            "collapsed": naming._collapsed("长" * 80),
            "task_name": naming._fallback_task_name("长" * 80),
            "session_title": naming._fallback_session_title("长" * 80),
        },
    ]
    summarize_cases = []
    original_build = naming.build_provider
    try:
        for name, content, error, query in [
            ("quotes_stripped", '  "Short name"  ', None, "rename the file"),
            ("truncated", "abcdefghijklmnopqrstuvwxyz", None, "rename the file"),
            ("provider_failure", None, RuntimeError("down"), "rename the file"),
            ("blank_reply", "   ", None, "rename the file"),
        ]:
            fake = _FakeProvider(content=content, error=error)
            naming.build_provider = lambda protocol, config, fake=fake: fake
            result = naming._summarize(
                naming._TASK_NAME_PROMPT,
                naming._TASK_NAME_MAX_LENGTH,
                "openai",
                None,
                query,
                naming._fallback_task_name,
            )
            summarize_cases.append(
                {
                    "name": name,
                    "content": content,
                    "query": query,
                    "error": error is not None,
                    "expected": result,
                    "messages": fake.calls[0]["messages"] if fake.calls else [],
                }
            )
    finally:
        naming.build_provider = original_build
    return {"fallbacks": fallbacks, "summarize": summarize_cases}


def memory_cases() -> dict:
    parse_inputs = [
        'Here is the array:\\n```json\\n[{"name":"tab-policy","type":"user","description":"Use tabs","body":"Indent with tabs.","scope":"persistent"}]\\n```',
        '[{"name":"temp","type":"project","description":"x","body":"y","scope":"current_task"},{"name":"real","type":"reference","description":"Ticket","body":"PROJ-1","scope":"persistent"},{"bad":1}]',
        '[{"name":"a","type":"user","description":"A","body":"B","scope":"persistent"},{"name":"b","type":"user","description":"B","body":"C","scope":"persistent"},{"name":"c","type":"user","description":"C","body":"D","scope":"persistent"},{"name":"d","type":"user","description":"D","body":"E","scope":"persistent"}]',
        "not json at all",
    ]
    parsed = [
        {"input": text, "expected": memory_extract.parse_candidates(text)}
        for text in parse_inputs
    ]

    book = MemoryBook(InMemoryMemoryStore(), task_id="task-memory", enabled=True)
    existing_record, error = parse_record(
        {
            "name": "existing-note",
            "type": "project",
            "description": "Existing fact",
            "body": "existing body",
        }
    )
    assert error is None
    book.save(existing_record)
    candidates = memory_extract.parse_candidates(
        json.dumps(
            [
                {
                    "name": "existing-note",
                    "type": "project",
                    "description": "Duplicate body",
                    "body": "existing body",
                    "scope": "persistent",
                },
                {
                    "name": "new-note",
                    "type": "user",
                    "description": "Use tabs",
                    "body": "Indent with tabs.",
                    "scope": "persistent",
                },
            ]
        )
    )
    saved = memory_extract.save_candidates(candidates, book)
    save_expected = {
        "saved": [{"name": item["name"], "type": item["type"], "description": item["description"], "body": item["body"], "source_task_id": item["source_task_id"]} for item in saved],
        "snapshot": [{"name": item["name"], "type": item["type"], "description": item["description"], "body": item["body"]} for item in book.snapshot()],
    }

    fake = _FakeProvider(
        content=json.dumps(
            [
                {
                    "name": "extracted",
                    "type": "feedback",
                    "description": "Prefer small commits",
                    "body": "Keep commits reviewable.",
                    "scope": "persistent",
                }
            ]
        )
    )
    original_build = memory_extract.build_provider
    try:
        memory_extract.build_provider = lambda protocol, config: fake
        existing = [
            {
                "name": "existing-note",
                "type": "project",
                "description": "Existing fact",
                "body": "existing body",
            }
        ]
        extracted = memory_extract.extract_memories(
            "please use tabs",
            "done",
            "openai",
            None,
            existing=existing,
        )
    finally:
        memory_extract.build_provider = original_build
    extract_expected = {
        "candidates": extracted,
        "call": fake.calls[0] if fake.calls else None,
    }
    return {
        "parse": parsed,
        "save": {
            "initial": [
                {
                    "name": "existing-note",
                    "type": "project",
                    "description": "Existing fact",
                    "body": "existing body",
                }
            ],
            "candidates": [
                {
                    "name": "existing-note",
                    "type": "project",
                    "description": "Duplicate body",
                    "body": "existing body",
                },
                {
                    "name": "new-note",
                    "type": "user",
                    "description": "Use tabs",
                    "body": "Indent with tabs.",
                },
            ],
            "expected": save_expected,
        },
        "extract": {
            "reply": fake.content,
            "expected": extract_expected,
        },
    }


def main() -> None:
    data = {
        "_source": "task_recovery/transcript.py, agent/runtime/naming.py, agent/runtime/memory_extract.py",
        "recovery": recovery_cases(),
        "naming": naming_cases(),
        "memory": memory_cases(),
    }
    output = Path(__file__).with_name("recovery.json")
    output.write_text(
        json.dumps(data, ensure_ascii=False, indent=1), encoding="utf-8", newline="\n"
    )
    print(f"wrote {output.name} {output.stat().st_size} bytes")


if __name__ == "__main__":
    main()
