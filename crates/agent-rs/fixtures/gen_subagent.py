"""Capture ``subagent`` contract and nested-loop behavior from the real Python code.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_subagent.py

The tool layer (``make_subagent_tool`` / ``subagent_impl``), the child registry
exclusions, the text clippers and every nested-loop scenario below are produced by
running the source's own ``SubagentRunner`` with a scripted provider, a real
``ToolRegistry`` and a real temporary workspace. The scenario events, final reports
and provider requests are therefore the source's own output; only the run id
(``<sa>``), the elapsed time (``<ms>``) and the temporary root (``<root>``) are
normalized.
"""

from __future__ import annotations

import copy
import json
import os
import re
import shutil
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace
from typing import Any, Dict, List, Optional

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.agent_loop.subagent import (  # noqa: E402
    DEFAULT_SUBAGENT_MAX_STEPS,
    EVENT_TEXT_LIMIT,
    SUBAGENT_SYSTEM_PROMPT,
    TITLE_LIMIT,
    _build_child_registry,
    _clip,
    _clip_text,
    _first_line,
    make_subagent_runner,
)
from agent.agent_loop.messages import _with_base_dir  # noqa: E402
from agent.tool_registry import ToolRegistry  # noqa: E402
from agent.tools.catalog import CHILD_EXCLUDED_TOOLS  # noqa: E402
from agent.tools.subagent import (  # noqa: E402
    NO_RUNNER_TEXT,
    make_subagent_tool,
)


def normalize_root(value: Any, root: Path) -> Any:
    if isinstance(value, dict):
        return {key: normalize_root(item, root) for key, item in value.items()}
    if isinstance(value, list):
        return [normalize_root(item, root) for item in value]
    if isinstance(value, str):
        for candidate in (str(root), root.as_posix()):
            if candidate:
                value = value.replace(candidate, "<root>")
        return value
    return value


def outcome_of(call) -> Dict[str, Any]:
    try:
        value = call()
    except Exception as exc:  # noqa: BLE001 - the exception is the fixture
        return {
            "error": str(exc),
            "type": type(exc).__name__,
            "reason": getattr(exc, "reason", None),
        }
    return {"value": value}


def tool_cases() -> List[Dict[str, Any]]:
    """``make_subagent_tool`` with and without a runner, plus argument conversion."""
    arguments = [
        {"prompt": "check a.txt"},
        {"prompt": "  padded brief  "},
        {"prompt": ""},
        {"prompt": "   "},
        {"prompt": None},
        {"prompt": False},
        {"prompt": 0},
        {"prompt": []},
        {"prompt": {}},
        {"prompt": 123},
        {"prompt": True},
        {"prompt": ["a", 1]},
        {"prompt": {"a": 1}},
        {},
        {"prompt": "check a.txt", "extra": 1},
        {"extra": 1},
    ]
    cases = []
    for index, args in enumerate(arguments):
        seen: List[str] = []

        def runner(prompt: str) -> str:
            seen.append(prompt)
            return f"report: {prompt}"

        direct = outcome_of(lambda: make_subagent_tool(runner)(**args))
        without = outcome_of(lambda: make_subagent_tool(None)(**args))
        cases.append(
            {
                "name": f"case_{index}",
                "arguments": args,
                "with_runner": {**direct, "received": list(seen)},
                "without_runner": without,
            }
        )

    return cases


def registry_cases() -> List[Dict[str, Any]]:
    """``ToolRegistry.execute_tool('subagent', ...)`` with and without a runner."""
    cases = []
    specs = [
        ("no_runner", {"prompt": "check a.txt"}, None),
        ("blank_prompt", {"prompt": "   "}, None),
        ("missing_prompt", {}, None),
        ("unexpected_keyword", {"prompt": "hi", "extra": 1}, None),
        ("unexpected_only", {"extra": 1}, None),
        ("with_runner", {"prompt": "check a.txt"}, lambda prompt: f"final: {prompt}"),
    ]
    for name, args, runner in specs:
        registry = ToolRegistry(enabled_tools=["subagent"])
        seen: List[str] = []
        if runner is not None:

            def bound(prompt: str, _runner=runner) -> Optional[str]:
                seen.append(prompt)
                return _runner(prompt)

            registry.subagent_runner = bound
        result = outcome_of(lambda: registry.execute_tool("subagent", args))
        cases.append(
            {
                "name": name,
                "arguments": args,
                "outcome": result,
                "seen": list(seen),
            }
        )
    return cases


def text_helper_cases() -> Dict[str, Any]:
    """The three clippers the runner uses for events."""
    long_text = "x" * (EVENT_TEXT_LIMIT + 5)
    return {
        "limits": {
            "event_text_limit": EVENT_TEXT_LIMIT,
            "title_limit": TITLE_LIMIT,
            "default_max_steps": DEFAULT_SUBAGENT_MAX_STEPS,
        },
        "clip_text": [
            {"value": value, "result": _clip_text(value)}
            for value in [
                None,
                "",
                "short",
                42,
                True,
                "é" * EVENT_TEXT_LIMIT,
                "é" * (EVENT_TEXT_LIMIT + 1),
                long_text,
            ]
        ],
        "clip": [
            {
                "value": value,
                "result": _clip(value, 5),
            }
            for value in [
                "short",
                "a longer string",
                {"key": "a longer string", "n": 7},
                ["short", "a longer string", None, {"inner": "abcdef"}],
                3,
                None,
            ]
        ],
        "first_line": [
            {"value": value, "result": _first_line(value)}
            for value in [
                "",
                "   ",
                "\n\n   Hello world   \nsecond",
                "single line",
                "z" * TITLE_LIMIT,
                "z" * (TITLE_LIMIT + 1),
                "line one\r\nline two",
                None,
            ]
        ],
    }


def child_registry_info(root: Path) -> Dict[str, Any]:
    registry = ToolRegistry(base_dir=str(root), task_id="task-subagent")
    child = _build_child_registry(registry)
    return {
        "excluded_tools": sorted(CHILD_EXCLUDED_TOOLS),
        "child_tools": sorted(child.tools.keys()),
    }


class ScriptedProvider:
    """A minimal provider for ``run_model_turn``: one-shot turns, no streaming."""

    wire_compatible_with_openai = True
    supports_streaming = False

    def __init__(self, turns: List[Dict[str, Any]]) -> None:
        self.config = SimpleNamespace(provider_protocol="openai", model="fake-model")
        self.turns = list(turns)
        self.requests: List[Dict[str, Any]] = []

    def build_request_payload(self, messages, tools=None, **kwargs):
        self.requests.append(
            {
                "messages": copy.deepcopy(messages),
                "tool_names": [item["function"]["name"] for item in (tools or [])],
                "kwargs": dict(kwargs),
            }
        )
        return {"messages": messages, "tools": tools or []}

    def chat_completion(self, messages, tools=None, **kwargs):
        if not self.turns:
            raise AssertionError("the subagent asked for more turns than scripted")
        turn = self.turns.pop(0)
        if turn.get("raise"):
            raise RuntimeError(turn["raise"])
        message = SimpleNamespace(
            role="assistant",
            content=turn.get("content", ""),
            tool_calls=[
                SimpleNamespace(
                    id=call_id,
                    type="function",
                    function=SimpleNamespace(name=name, arguments=json.dumps(args)),
                )
                for name, args, call_id in turn.get("calls", [])
            ],
            reasoning="",
        )
        return SimpleNamespace(
            choices=[
                SimpleNamespace(
                    message=message,
                    finish_reason="tool_calls" if turn.get("calls") else "stop",
                )
            ],
            usage=SimpleNamespace(
                prompt_tokens=1, completion_tokens=1, total_tokens=2
            ),
        )


def scenario(
    name: str,
    *,
    prompt: str,
    turns: List[Dict[str, Any]],
    root: Path,
    max_steps: int = DEFAULT_SUBAGENT_MAX_STEPS,
    stop_threshold: Optional[int] = None,
) -> Dict[str, Any]:
    provider = ScriptedProvider(turns)
    scripted_turns = copy.deepcopy(turns)
    registry = ToolRegistry(base_dir=str(root), task_id="task-subagent")
    events: List[Any] = []
    calls = {"stop": 0}

    def should_stop() -> bool:
        calls["stop"] += 1
        return stop_threshold is not None and calls["stop"] >= stop_threshold

    runner = make_subagent_runner(
        registry=registry,
        provider=provider,
        event_sink=lambda task_id, event: events.append(event),
        task_id="task-subagent",
        should_stop=should_stop,
        max_steps=max_steps,
        stream=False,
    )
    report = runner(prompt)
    rendered_events = []
    for event in events:
        data = normalize_root(event.data, root)
        if isinstance(data, dict):
            if "subagent_id" in data:
                data["subagent_id"] = "<sa>"
            if "duration_ms" in data:
                data["duration_ms"] = "<ms>"
        category = getattr(event.category, "value", event.category)
        rendered_events.append(
            {
                "task_id": event.task_id,
                "category": category,
                "title": event.title,
                "data": data,
            }
        )
    requests = []
    for index, request in enumerate(provider.requests):
        requests.append(
            {
                "step": index + 1,
                "messages": normalize_root(request["messages"], root),
                "tool_names": request["tool_names"],
                "kwargs": request["kwargs"],
            }
        )
    return {
        "name": name,
        "prompt": normalize_root(prompt, root),
        "max_steps": max_steps,
        "stop_threshold": stop_threshold,
        "turns": scripted_turns,
        "report": normalize_root(report, root),
        "events": rendered_events,
        "requests": requests,
        "stop_calls": calls["stop"],
    }


def scenarios(root: Path) -> List[Dict[str, Any]]:
    read_notes = {
        "calls": [
            ("read_file", {"file_path": "notes.txt", "encoding": "utf-8"}, "call-1")
        ]
    }
    return [
        scenario(
            "direct_answer",
            prompt="Do the thing",
            turns=[{"content": "All done."}],
            root=root,
        ),
        scenario(
            "tool_then_answer",
            prompt="Read notes.txt and report",
            turns=[read_notes, {"content": "The file says hello."}],
            root=root,
        ),
        scenario(
            "child_cannot_delegate",
            prompt="Try to delegate",
            turns=[
                {"calls": [("subagent", {"prompt": "nested"}, "call-shadow")]},
                {"content": "stopped"},
            ],
            root=root,
        ),
        scenario(
            "step_limit",
            prompt="Keep reading",
            turns=[
                {
                    "calls": [
                        (
                            "read_file",
                            {"file_path": "notes.txt", "encoding": "utf-8"},
                            "c1",
                        )
                    ]
                },
                {
                    "calls": [
                        (
                            "read_file",
                            {"file_path": "notes.txt", "encoding": "utf-8"},
                            "c2",
                        )
                    ]
                },
            ],
            root=root,
            max_steps=2,
        ),
        scenario(
            "stop_before_first_step",
            prompt="Never starts",
            turns=[],
            root=root,
            stop_threshold=1,
        ),
        scenario(
            "stop_before_second_tool_call",
            prompt="Two calls",
            turns=[
                {
                    "calls": [
                        (
                            "read_file",
                            {"file_path": "notes.txt", "encoding": "utf-8"},
                            "c1",
                        ),
                        (
                            "read_file",
                            {"file_path": "notes.txt", "encoding": "utf-8"},
                            "c2",
                        ),
                    ]
                },
                {"content": "never reached"},
            ],
            root=root,
            stop_threshold=3,
        ),
        scenario(
            "model_error",
            prompt="Failure case",
            turns=[{"raise": "boom"}],
            root=root,
        ),
        scenario(
            "failing_child_tool",
            prompt="Compute without code",
            turns=[
                {"calls": [("code_interpreter", {}, "call-bad")]},
                {"content": "code_interpreter needs code."},
            ],
            root=root,
        ),
        scenario(
            "long_first_line",
            prompt="x" * 70 + "\nsecond line",
            turns=[{"content": "short"}],
            root=root,
        ),
    ]


def main() -> None:
    root = Path(tempfile.mkdtemp(prefix="subagent-fixture-"))
    try:
        (root / "notes.txt").write_bytes(b"hello subagent\n")
        data = {
            "_source": "agent/tools/subagent/*.py + agent/agent_loop/subagent.py",
            "no_runner_text": NO_RUNNER_TEXT,
            "system_prompt": normalize_root(
                _with_base_dir(SUBAGENT_SYSTEM_PROMPT, str(root)), root
            ),
            "tool_cases": tool_cases(),
            "registry_cases": registry_cases(),
            "text_helpers": text_helper_cases(),
            "child_registry": child_registry_info(root),
            "scenarios": scenarios(root),
        }
    finally:
        shutil.rmtree(root, ignore_errors=True)
    text = json.dumps(data, ensure_ascii=False, indent=1)
    (HERE / "subagent.json").write_text(text, encoding="utf-8")
    print("wrote subagent.json", len(text), "bytes")


if __name__ == "__main__":
    main()
