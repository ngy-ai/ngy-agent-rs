"""Case builder for the `compact_history` section of `compaction.json`.

Kept apart from `gen_compaction.py` so neither generator file grows past the
700-line ceiling. Every value comes from calling the real Python
`agent.agent_loop.compact_history` module.
"""

from __future__ import annotations

import copy
import json
import re
import shutil
import tempfile
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from agent.agent_loop import compact_history as compact_module
from agent.agent_loop.compact_history import compact_history

STAMP_RE = re.compile(r"transcript-\d{8}-\d{6}-[0-9a-f]{6}")


class Collector:
    def __init__(self):
        self.events = []

    def __call__(self, task_id, event):
        self.events.append(
            {
                "category": event.category.value,
                "title": event.title,
                "data": event.data,
                "collapsed": event.collapsed,
            }
        )


def normalise(value, workspace: Path):
    if isinstance(value, str):
        text = value.replace(workspace.as_posix(), "<WS>").replace(str(workspace), "<WS>")
        return STAMP_RE.sub("transcript-<STAMP>", text)
    if isinstance(value, list):
        return [normalise(item, workspace) for item in value]
    if isinstance(value, dict):
        return {key: normalise(item, workspace) for key, item in value.items()}
    return value


def with_workspace(callback):
    root = Path(tempfile.mkdtemp(prefix="ngy-compact-"))
    workspace = root / "workspace"
    workspace.mkdir()
    try:
        return normalise(callback(workspace), workspace)
    finally:
        shutil.rmtree(root, ignore_errors=True)


def system(text="system"):
    return {"role": "system", "content": text}


def user(text="question"):
    return {"role": "user", "content": text}


def assistant(text="answer", call_ids=()):
    message = {"role": "assistant", "content": text}
    if call_ids:
        message["tool_calls"] = [
            {
                "id": call_id,
                "type": "function",
                "function": {"name": "read_file", "arguments": "{}"},
            }
            for call_id in call_ids
        ]
    return message


def tool(call_id, text="result"):
    return {"role": "tool", "tool_call_id": call_id, "name": "read_file", "content": text}


def old_and_tail(old_size=3000, old_count=3, tail_size=100):
    messages = [system(), user("start")]
    for _ in range(old_count):
        messages.append(assistant("o" * old_size))
    for index in range(compact_module.KEEP_RECENT_MESSAGES):
        messages.append(user(f"recent-{index}-{'-' * tail_size}"))
    return messages


class Response:
    def __init__(self, content):
        self.choices = [SimpleNamespace(message=SimpleNamespace(content=content))]


class FakeProvider:
    def __init__(self, reply="Goal: ship it\nRemaining: nothing", error=None, protocol="openai"):
        self.provider_protocol = protocol
        self.config = SimpleNamespace(provider_protocol=protocol, model="fake-model")
        self.reply = reply
        self.error = error
        self.calls = []

    def chat_completion(self, messages, **kwargs):
        self.calls.append({"messages": messages, "kwargs": kwargs})
        if self.error is not None:
            raise self.error
        return Response(self.reply)


def compact_cases():
    cases = []

    def split_case(name, messages):
        head, old, tail = compact_module._split(messages)
        cases.append(
            {
                "name": f"split_{name}",
                "messages": messages,
                "expected": {"head": head, "old": old, "tail": tail},
            }
        )

    split_case("system_head", [system("one"), system("two")] + [user(f"q{i}") if i % 2 == 0 else assistant("a") for i in range(6)])
    split_case("tail_five", old_and_tail(old_size=10, old_count=3, tail_size=10))
    split_case(
        "tool_cut",
        [system(), user("q")]
        + [assistant("a" * 3000) for _ in range(6)]
        + [assistant("", call_ids=tuple(f"c{i}" for i in range(5)))]
        + [tool(f"c{i}", "r" * 3000) for i in range(5)],
    )

    input_cases = [
        ("cap_message", [tool("c0", "x" * 20000)], 0),
        ("middle_dropped", [user(f"message-{index}-" + "y" * 100) for index in range(40)], 4000),
        (
            "image_placeholder",
            [user(["screenshot", {"type": "image_url", "image_url": {"url": "data:image/png;base64," + "A" * 5000}}])],
            0,
        ),
        ("tool_calls", [assistant("", call_ids=("c0",))], 0),
    ]
    for name, messages, limit in input_cases:
        cases.append(
            {
                "name": f"summary_input_{name}",
                "messages": messages,
                "limit": limit,
                "expected": {
                    "input": compact_module._summary_input(messages, limit),
                    "budget": compact_module.summary_input_budget(limit),
                },
            }
        )

    def run(messages, workspace, **kwargs):
        before = copy.deepcopy(messages)
        fake = kwargs.pop("provider", FakeProvider())
        sink = Collector()
        summary = compact_history(
            messages,
            kwargs.pop("active_request", "do the thing"),
            fake,
            base_dir=str(workspace),
            event_sink=sink,
            task_id="task-compact",
            step=1,
            **kwargs,
        )
        return {
            "before": before,
            "messages": messages,
            "summary": summary,
            "events": sink.events,
            "calls": fake.calls,
        }

    def add(name, builder, **kwargs):
        provider = kwargs.get("provider")
        if provider is None:
            provider_meta = {
                "reply": "Goal: ship it\nRemaining: nothing",
                "error": False,
                "protocol": "openai",
            }
        else:
            provider_meta = {
                "reply": provider.reply,
                "error": provider.error is not None,
                "protocol": provider.provider_protocol,
            }
        cases.append(
            {
                "name": name,
                "kwargs": {key: value for key, value in kwargs.items() if key != "provider"},
                "provider": provider_meta,
                "expected": with_workspace(lambda ws: builder(ws, **kwargs)),
            }
        )

    add("compacted", lambda ws, **kw: run(old_and_tail(), ws, **kw), target_chars=10**9)
    add(
        "compacted_with_request",
        lambda ws, **kw: run(old_and_tail(), ws, active_request="fix the failing test", **kw),
        target_chars=10**9,
    )
    add("projection_skips", lambda ws, **kw: run(old_and_tail(), ws, **kw), target_chars=1000)
    add("nothing_to_summarize", lambda ws, **kw: run([system(), user("q"), assistant("a")], ws, **kw), target_chars=10**9)
    add(
        "nothing_to_summarize_without_target",
        lambda ws, **kw: run([system(), user("q"), assistant("a")], ws, **kw),
    )
    add("disabled", lambda ws, **kw: run(old_and_tail(), ws, **kw), target_chars=10**9, enabled=False)
    add(
        "provider_error",
        lambda ws, **kw: run(old_and_tail(), ws, **kw),
        target_chars=10**9,
        provider=FakeProvider(error=RuntimeError("provider down")),
    )
    add(
        "empty_summary",
        lambda ws, **kw: run(old_and_tail(), ws, **kw),
        target_chars=10**9,
        provider=FakeProvider(reply="   "),
    )
    add(
        "long_summary_truncated",
        lambda ws, **kw: run(old_and_tail(), ws, **kw),
        target_chars=10**9,
        provider=FakeProvider(reply="s" * (compact_module.SUMMARY_CHAR_ESTIMATE * 3)),
    )
    add(
        "gemini_summary",
        lambda ws, **kw: run(old_and_tail(), ws, **kw),
        target_chars=10**9,
        provider=FakeProvider(protocol="gemini"),
    )

    def transcript_write_fails():
        messages = old_and_tail()
        before = copy.deepcopy(messages)
        sink = Collector()
        with patch.object(compact_module, "write_transcript", side_effect=OSError("disk full")):
            summary = compact_history(
                messages,
                "do the thing",
                FakeProvider(),
                base_dir=str(Path(tempfile.mkdtemp(prefix="ngy-compact-"))),
                event_sink=sink,
                task_id="task-compact",
                step=1,
                target_chars=10**9,
            )
        return {"before": before, "messages": messages, "summary": summary, "events": sink.events, "calls": []}

    cases.append({"name": "transcript_write_fails", "expected": transcript_write_fails()})

    for name, protocol in [("token_cap_openai", "openai"), ("token_cap_gemini", "gemini")]:
        fake = FakeProvider(protocol=protocol)
        cases.append(
            {
                "name": name,
                "expected": compact_module._token_cap(fake),
            }
        )
    cases.append(
        {
            "name": "summary_enabled",
            "expected": {
                "default": compact_module.summary_enabled(),
                "explicit_false": compact_module.summary_enabled(False),
                "explicit_true": compact_module.summary_enabled(True),
            },
        }
    )
    return cases
