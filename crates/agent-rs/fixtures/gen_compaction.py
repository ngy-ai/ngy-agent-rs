"""Capture the four compaction steps from the real Python implementations.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_compaction.py

Each case runs the real `snip_compact`, `result_budget`, `micro_compact` or
`compact_history` function against a temporary workspace, then records the
messages, summary, event list and files it produced. Temporary workspace paths
and random transcript stamps are normalized to `<WS>` / `<STAMP>`.
"""

from __future__ import annotations

import copy
import json
import os
import re
import shutil
import tempfile
from pathlib import Path
from unittest.mock import patch

from agent.agent_loop import micro_compact, result_budget, snip_compact, transcript
from agent.agent_loop.micro_compact import (
    apply_micro_compact,
    estimate_chars,
    fit_tool_results,
    mark_seen,
    prepare_context,
    resolve_context_limit,
)
from agent.agent_loop.result_budget import apply_result_budget
from agent.agent_loop.snip_compact import apply_snip_compact

from compaction_history_cases import compact_cases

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


def alternating(count):
    return [user(f"q{index}") if index % 2 == 0 else assistant(f"a{index}") for index in range(count)]


def results_messages(sizes, start=0):
    messages = [system(), user("start")]
    for offset, size in enumerate(sizes):
        call_id = f"c{start + offset}"
        messages.append(assistant("", call_ids=(call_id,)))
        messages.append(tool(call_id, "x" * size))
    return messages


def estimate_cases():
    image = {"type": "image_url", "image_url": {"url": "data:image/png;base64," + "A" * 5000}}
    cases = [
        {"name": "empty", "messages": []},
        {"name": "text", "messages": [user("q" * 1000)]},
        {
            "name": "arguments",
            "messages": [
                {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [
                        {
                            "id": "call-1",
                            "type": "function",
                            "function": {"name": "read_file", "arguments": "a" * 5000},
                        }
                    ],
                }
            ],
        },
        {"name": "image", "messages": [user(["screenshot", image])]},
        {"name": "image_large", "messages": [user(["screenshot", {"type": "image_url", "image_url": {"url": "data:image/png;base64," + "A" * 500000}}])]},
    ]
    for case in cases:
        case["expected"] = estimate_chars(case["messages"])
    return cases


def limit_cases():
    old = os.environ.pop(micro_compact.CONTEXT_LIMIT_ENV, None)
    try:
        cases = []
        for name, configured, model in [
            ("model_window", None, 8000),
            ("default", None, 0),
            ("explicit_zero", 0, 8000),
            ("explicit", 99, 8000),
        ]:
            cases.append(
                {
                    "name": name,
                    "configured": configured,
                    "model_max_input_tokens": model,
                    "expected": resolve_context_limit(configured, model),
                }
            )
        with patch.dict(os.environ, {micro_compact.CONTEXT_LIMIT_ENV: "1234"}):
            cases.append(
                {
                    "name": "env_override",
                    "configured": None,
                    "model_max_input_tokens": 8000,
                    "expected": resolve_context_limit(None, 8000),
                }
            )
        with patch.dict(os.environ, {micro_compact.CONTEXT_LIMIT_ENV: "-5"}):
            cases.append(
                {
                    "name": "env_disables",
                    "configured": None,
                    "model_max_input_tokens": 8000,
                    "expected": resolve_context_limit(None, 8000),
                }
            )
        return cases
    finally:
        if old is not None:
            os.environ[micro_compact.CONTEXT_LIMIT_ENV] = old


def snip_cases():
    def run(messages, workspace, **kwargs):
        before = copy.deepcopy(messages)
        sink = Collector()
        before = [dict(message) for message in messages]
        summary = apply_snip_compact(
            messages,
            base_dir=str(workspace),
            event_sink=sink,
            task_id="task-snip",
            step=1,
            **kwargs,
        )
        files = sorted(path.name[:19] + "..." for path in (workspace / ".ngy-agent" / ".transcripts").glob("*.jsonl"))
        return {
            "before": before,
            "after": messages,
            "summary": summary,
            "events": sink.events,
            "transcript_count": len(files),
        }

    definitions = [
        ("short", lambda: [system(), user()] + alternating(20), {}),
        ("window", lambda: [system(), user("the question")] + alternating(58), {}),
        ("below_batch", lambda: [system(), user()] + alternating(51), {}),
        ("head_tool_turn", lambda: [system(), user("go"), assistant("", call_ids=("c1", "c2", "c3")), tool("c1"), tool("c2"), tool("c3")] + alternating(54), {}),
        (
            "tail_tool_turn",
            lambda: [system(), user("go")] + alternating(9) + [assistant("", call_ids=("c1", "c2", "c3")), tool("c1"), tool("c2"), tool("c3")] + alternating(45),
            {},
        ),
        (
            "orphan_reported",
            lambda: [system(), user()] + alternating(48) + [tool("ghost")] + alternating(9),
            {},
        ),
        ("zero_disables", lambda: [system(), user()] + alternating(58), {"max_messages": 0}),
    ]
    cases = []
    for name, build, kwargs in definitions:
        cases.append(
            {
                "name": name,
                "kwargs": kwargs,
                "expected": with_workspace(lambda ws, build=build, kwargs=kwargs: run(build(), ws, **kwargs)),
            }
        )
    return cases


def result_budget_cases():
    def run(messages, workspace, **kwargs):
        before = copy.deepcopy(messages)
        sink = Collector()
        summary = apply_result_budget(
            messages,
            base_dir=str(workspace),
            event_sink=sink,
            task_id="task-budget",
            step=1,
            **kwargs,
        )
        directory = workspace / ".ngy-agent" / ".task_outputs" / "tool-results"
        files = {}
        if directory.exists():
            ignore = directory / ".gitignore"
            files[".gitignore"] = ignore.read_text(encoding="utf-8") if ignore.exists() else None
            for path in sorted(directory.glob("*.txt")):
                data = path.read_bytes()
                files[path.name] = {"bytes": len(data), "has_nul": b"\x00" in data}
        return {"before": before, "messages": messages, "summary": summary, "events": sink.events, "files": files}

    def make(defn, **run_kwargs):
        return {
            "name": defn[0],
            "kwargs": run_kwargs,
            "expected": with_workspace(lambda ws: run(defn[1](), ws, **run_kwargs)),
        }

    cases = [
        make(("within_budget", lambda: [tool("call-a", "a" * 1000), tool("call-b", "b" * 2000)])),
        make(("largest_first", lambda: [tool("call-small", "c" * 5000), tool("call-big", "a" * 120000), tool("call-middle", "b" * 100000)])),
        make(("fallback_small", lambda: [tool(f"call-{index}", str(index) * 29000) for index in range(8)])),
        make(("nul_bytes", lambda: [tool("call-nul", "A" * 100 + "\x00" + "B" * 250000)])),
        make(("too_short", lambda: [tool("call-tiny", "t" * 1200)]), max_chars=500),
        make(
            ("only_latest_batch", lambda: [tool("call-history", "h" * 250000), tool("call-new", "n" * 1000)]),
            batch_start=1,
        ),
    ]

    def failed():
        messages = [tool("call-fail", "y" * 250000)]
        before = copy.deepcopy(messages)
        sink = Collector()
        with patch.object(result_budget, "persist_text", side_effect=OSError("disk full")):
            summary = apply_result_budget(
                messages,
                base_dir=str(Path(tempfile.mkdtemp(prefix="ngy-budget-"))),
                event_sink=sink,
                task_id="task-budget",
                step=1,
            )
        return {"before": before, "messages": messages, "summary": summary, "events": sink.events}

    cases.append({"name": "failed_write", "kwargs": {}, "expected": failed()})
    return cases


def micro_cases():
    def run_micro(messages, workspace, seen_ids, target, **kwargs):
        before = copy.deepcopy(messages)
        sink = Collector()
        seen = set(seen_ids)
        summary = apply_micro_compact(
            messages,
            seen,
            target,
            base_dir=str(workspace),
            event_sink=sink,
            task_id="task-micro",
            step=1,
            **kwargs,
        )
        files = sorted(path.name for path in (workspace / ".ngy-agent" / ".task_outputs" / "tool-results").glob("*.txt")) if (workspace / ".ngy-agent" / ".task_outputs" / "tool-results").exists() else []
        return {"before": before, "messages": messages, "summary": summary, "events": sink.events, "files": files}

    def run_fit(messages, workspace, seen_ids, target):
        before = copy.deepcopy(messages)
        sink = Collector()
        summary = fit_tool_results(
            messages,
            set(seen_ids),
            target,
            base_dir=str(workspace),
            event_sink=sink,
            task_id="task-micro",
            step=1,
        )
        return {"before": before, "messages": messages, "summary": summary, "events": sink.events}

    def run_prepare(messages, workspace, seen_ids, **kwargs):
        before = copy.deepcopy(messages)
        sink = Collector()
        summary = prepare_context(
            messages,
            set(seen_ids),
            base_dir=str(workspace),
            event_sink=sink,
            task_id="task-micro",
            step=1,
            **kwargs,
        )
        return {"before": before, "messages": messages, "summary": summary, "events": sink.events}

    cases = []

    def add_micro(name, sizes, seen_count=None, target=0):
        def build():
            messages = results_messages(sizes)
            seen = [f"c{index}" for index in range(len(sizes) if seen_count is None else seen_count)]
            return with_workspace(lambda ws: run_micro(messages, ws, seen, target))
        seen = [f"c{index}" for index in range(len(sizes) if seen_count is None else seen_count)]
        cases.append(
            {
                "name": name,
                "seen": seen,
                "target": target,
                "expected": build(),
            }
        )

    add_micro("oldest_consumed", [5000] * 6, 6, 0)
    def stops_at_target():
        messages = results_messages([5000] * 6)
        target = estimate_chars(messages) - 100
        return with_workspace(lambda ws: run_micro(messages, ws, [f"c{i}" for i in range(6)], target))

    stop_target = estimate_chars(results_messages([5000] * 6)) - 100
    cases.append(
        {
            "name": "stops_at_target",
            "seen": [f"c{i}" for i in range(6)],
            "target": stop_target,
            "expected": stops_at_target(),
        }
    )
    add_micro("unseen_untouched", [5000] * 6, 4, 0)
    add_micro("short_untouched", [micro_compact.MIN_SHRINK_CHARS] * 6, 6, 0)

    def pointer():
        messages = results_messages([5000] * 6)
        messages[3]["content"] = "<persisted-output>\nFull output: /somewhere/c0.txt\n" + "p" * 400
        return with_workspace(lambda ws: run_micro(messages, ws, [f"c{i}" for i in range(6)], 0))
    cases.append(
        {
            "name": "pointer_untouched",
            "seen": [f"c{i}" for i in range(6)],
            "target": 0,
            "expected": pointer(),
        }
    )

    def fit_largest():
        messages = results_messages([50000, 10000])
        target = estimate_chars(messages) - 10000
        return with_workspace(lambda ws: run_fit(messages, ws, [], target))
    fit_messages = results_messages([50000, 10000])
    cases.append(
        {
            "name": "fit_largest_unread",
            "seen": [],
            "target": estimate_chars(fit_messages) - 10000,
            "expected": fit_largest(),
        }
    )

    def fit_only_unread():
        messages = results_messages([50000, 10000])
        target = estimate_chars(messages) - 10000
        return with_workspace(lambda ws: run_fit(messages, ws, ["c0"], target))
    cases.append(
        {
            "name": "fit_only_unread",
            "seen": ["c0"],
            "target": estimate_chars(fit_messages) - 10000,
            "expected": fit_only_unread(),
        }
    )

    def prepare_micro_before_fit():
        messages = results_messages([5000] * 4)
        messages.append(assistant("", call_ids=("unread",)))
        messages.append(tool("unread", "u" * 50000))
        seen = [f"c{i}" for i in range(4)]
        return with_workspace(lambda ws: run_prepare(messages, ws, seen, context_limit=20000))
    cases.append(
        {
            "name": "prepare_micro_before_fit",
            "seen": [f"c{i}" for i in range(4)],
            "context_limit": 20000,
            "expected": prepare_micro_before_fit(),
        }
    )

    def prepare_under_limit():
        messages = results_messages([5000] * 6)
        return with_workspace(lambda ws: run_prepare(messages, ws, [f"c{i}" for i in range(6)], context_limit=10**9))
    cases.append(
        {
            "name": "prepare_under_limit",
            "seen": [f"c{i}" for i in range(6)],
            "context_limit": 10**9,
            "expected": prepare_under_limit(),
        }
    )

    def prepare_disabled():
        messages = results_messages([5000] * 6)
        return with_workspace(lambda ws: run_prepare(messages, ws, [f"c{i}" for i in range(6)], context_limit=0))
    cases.append(
        {
            "name": "prepare_disabled",
            "seen": [f"c{i}" for i in range(6)],
            "context_limit": 0,
            "expected": prepare_disabled(),
        }
    )

    def prepare_still_over():
        messages = results_messages([5000] * 6)
        for index in (3, 4, 5):
            messages[index * 2 + 3]["content"] = "<persisted-output>\nFull output: /elsewhere\n" + "p" * 3000
        return with_workspace(lambda ws: run_prepare(messages, ws, [f"c{i}" for i in range(6)], context_limit=2000))
    cases.append(
        {
            "name": "prepare_still_over",
            "seen": [f"c{i}" for i in range(6)],
            "context_limit": 2000,
            "expected": prepare_still_over(),
        }
    )

    seen = set()
    seen_messages = [assistant("", call_ids=("c0", "c1")), tool("c0"), tool("c1"), user("q")]
    mark_seen(seen, seen_messages)
    cases.append(
        {
            "name": "mark_seen",
            "messages": seen_messages,
            "expected": sorted(seen),
        }
    )

    def failed():
        messages = results_messages([5000] * 6)
        before = copy.deepcopy(messages)
        sink = Collector()
        with patch.object(micro_compact, "persist_text", side_effect=OSError("disk full")):
            summary = apply_micro_compact(
                messages,
                {f"c{i}" for i in range(6)},
                0,
                base_dir=str(Path(tempfile.mkdtemp(prefix="ngy-micro-"))),
                event_sink=sink,
                task_id="task-micro",
                step=1,
            )
        return {"before": before, "messages": messages, "summary": summary, "events": sink.events}
    cases.append(
        {
            "name": "failed_write",
            "seen": [f"c{i}" for i in range(6)],
            "target": 0,
            "expected": failed(),
        }
    )

    return cases


def main() -> None:
    data = {
        "_source": "agent/agent_loop/{snip_compact,result_budget,micro_compact,compact_history}.py",
        "estimate": estimate_cases(),
        "limits": limit_cases(),
        "snip": snip_cases(),
        "result_budget": result_budget_cases(),
        "micro": micro_cases(),
        "compact": compact_cases(),
    }
    output = Path(__file__).with_name("compaction.json")
    output.write_text(json.dumps(data, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    print(f"wrote {output.name} {output.stat().st_size} bytes")


if __name__ == "__main__":
    main()
