"""Runtime scenarios for ``gen_workflow.py``, run through the real Python engine.

Every scenario is built from the same script templates the Rust replay builds
(listed in ``TEMPLATES``), and each ``agent()`` answer comes from a scripted
runner standing in for the model. Only the run id (``<run_id>``) and the
temporary workspace root (``<root>``) are normalized.
"""

from __future__ import annotations

import copy
import json
import os
import shutil
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Dict, List, Optional
from unittest.mock import patch

PYROOT = Path(r"E:\projects\ngy-py-agent")
if str(PYROOT) not in sys.path:
    sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.workflows import (  # noqa: E402
    RunnerOutput,
    WorkflowRegistry,
    WorkflowRuntime,
)
from agent.workflows.builtin import default_registry  # noqa: E402
from agent.workflows.errors import WorkflowInputError  # noqa: E402
from agent.workflows.store import run_lock, workflow_directory  # noqa: E402

FINDINGS = {
    "type": "object",
    "required": ["findings"],
    "properties": {
        "findings": {
            "type": "array",
            "items": {
                "type": "object",
                "required": ["title", "severity"],
                "properties": {
                    "title": {"type": "string"},
                    "severity": {"type": "string", "enum": ["high", "medium", "low"]},
                },
            },
        }
    },
}

VERDICT = {
    "type": "object",
    "required": ["isReal", "reason"],
    "properties": {
        "isReal": {"type": "boolean"},
        "reason": {"type": "string"},
    },
}

REVIEW_FINDINGS = {
    "correctness": [{"title": "Off by one", "severity": "medium"}],
    "security": [
        {"title": "SQL injection", "severity": "high"},
        {"title": "Weak hash", "severity": "low"},
    ],
    "performance": [],
    "style": [{"title": "Long function", "severity": "low"}],
}


class Emitter:
    def __init__(self) -> None:
        self.events: List[Dict[str, Any]] = []

    def publish(self, category: Any, title: str, data: Any = None, **_kwargs: Any) -> None:
        value = getattr(category, "value", category)
        self.events.append(
            {
                "category": str(value),
                "title": title,
                "data": copy.deepcopy(data or {}),
            }
        )


class ScenarioRunner:
    def __init__(self, mode: str, answers: Optional[List[Dict[str, Any]]] = None, tokens: int = 7) -> None:
        self.mode = mode
        self.answers = list(answers or [])
        self.tokens = tokens
        self.calls: List[Dict[str, Any]] = []

    def run(self, prompt: str, schema: Any = None, label: Optional[str] = None) -> RunnerOutput:
        self.calls.append(
            {"prompt": prompt, "schema": copy.deepcopy(schema), "label": label}
        )
        if self.mode == "queue":
            answer = self.answers.pop(0)
            return RunnerOutput(
                value=copy.deepcopy(answer.get("value")),
                tokens=int(answer.get("tokens", self.tokens)),
            )
        if self.mode == "echo_label_prompt":
            return RunnerOutput(value={"label": label, "prompt": prompt}, tokens=self.tokens)
        if self.mode == "echo_ok_label":
            return RunnerOutput(value={"ok": label}, tokens=self.tokens)
        if self.mode == "review":
            return RunnerOutput(value=self._review_answer(prompt), tokens=self.tokens)
        if self.mode == "review_empty":
            if prompt.startswith("Review this change context"):
                return RunnerOutput(value={"findings": []}, tokens=self.tokens)
            return RunnerOutput(value={"isReal": True, "reason": "reproduced"}, tokens=self.tokens)
        raise AssertionError(f"unknown runner mode: {self.mode}")

    @staticmethod
    def _review_answer(prompt: str) -> Dict[str, Any]:
        if prompt.startswith("Review this change context for "):
            dimension = prompt.split("Review this change context for ", 1)[1].split(" issues.", 1)[0]
            return {"findings": copy.deepcopy(REVIEW_FINDINGS.get(dimension, []))}
        if "Finding:\nWeak hash " in prompt:
            return {"isReal": False, "reason": "not reproduced"}
        return {"isReal": True, "reason": "reproduced"}


def _single_agent_registry(name: str = "sample", prompt_text: str = "audit") -> WorkflowRegistry:
    registry = WorkflowRegistry()

    async def sample(ctx: Any, args: Dict[str, Any]) -> Dict[str, Any]:
        ctx.phase("Review")
        out = await ctx.agent(
            f"{prompt_text} {args.get('text', '')}", schema=FINDINGS, label="audit"
        )
        ctx.log(f"findings: {len(out['findings'])}")
        return {"findings": out["findings"]}

    registry.register(
        {"name": name, "description": "one audit step", "phases": ["Review"]}, sample
    )
    return registry


def _pair_registry(prompt_a: str) -> WorkflowRegistry:
    registry = WorkflowRegistry()

    async def pair(ctx: Any, args: Dict[str, Any]) -> Dict[str, Any]:
        first = await ctx.agent(prompt_a, label="a")
        second = await ctx.agent("unchanged b", label="b")
        return {"first": first, "second": second}

    registry.register({"name": "pair", "description": "two steps"}, pair)
    return registry


def _pipeline_registry() -> WorkflowRegistry:
    registry = WorkflowRegistry()

    async def script(ctx: Any, args: Dict[str, Any]) -> Dict[str, Any]:
        seen: List[Any] = []

        async def stage_one(_value: Any, item: Any, _index: int) -> Any:
            seen.append(["one", item])
            return item

        async def stage_two(value: Any, item: Any, _index: int) -> Any:
            seen.append(["two", item])
            return f"{value}!"

        items = await ctx.pipeline(["a", "b", "c"], stage_one, stage_two)
        return {"items": items, "seen": sorted(seen)}

    registry.register({"name": "pipe", "description": "stages"}, script)
    return registry


def _parallel_registry() -> WorkflowRegistry:
    registry = WorkflowRegistry()

    async def script(ctx: Any, args: Dict[str, Any]) -> Dict[str, Any]:
        async def slow() -> str:
            time.sleep(0.05)
            return "slow"

        async def fast() -> str:
            return "fast"

        return {"results": await ctx.parallel([slow, fast])}

    registry.register({"name": "fan", "description": "fan out"}, script)
    return registry


def _free_registry() -> WorkflowRegistry:
    registry = WorkflowRegistry()

    async def script(ctx: Any, args: Dict[str, Any]) -> Dict[str, Any]:
        return {"value": await ctx.agent("anything")}

    registry.register({"name": "free", "description": "no schema"}, script)
    return registry


def _many_registry() -> WorkflowRegistry:
    registry = WorkflowRegistry()

    async def script(ctx: Any, args: Dict[str, Any]) -> Dict[str, Any]:
        for index in range(3):
            await ctx.agent(f"step {index}", label=f"step-{index}")
        return {"ok": True}

    registry.register({"name": "many", "description": "three steps"}, script)
    return registry


def _nesting_registry() -> WorkflowRegistry:
    registry = WorkflowRegistry()

    async def inner(ctx: Any, args: Dict[str, Any]) -> Any:
        return await ctx.workflow("inner")

    async def outer(ctx: Any, args: Dict[str, Any]) -> Any:
        return await ctx.workflow("inner")

    registry.register({"name": "inner", "description": "inner"}, inner)
    registry.register({"name": "outer", "description": "outer"}, outer)
    return registry


def _two_workflows_registry() -> WorkflowRegistry:
    registry = WorkflowRegistry()

    async def first(ctx: Any, args: Dict[str, Any]) -> Dict[str, Any]:
        return {"first": True}

    async def second(ctx: Any, args: Dict[str, Any]) -> Dict[str, Any]:
        return {"second": True}

    registry.register({"name": "first", "description": "first"}, first)
    registry.register({"name": "second", "description": "second"}, second)
    return registry


TEMPLATES = {
    "single_agent": lambda variant: _single_agent_registry(),
    "pair": lambda variant: _pair_registry("changed a" if variant == "changed" else "original a"),
    "pipeline": lambda variant: _pipeline_registry(),
    "parallel": lambda variant: _parallel_registry(),
    "free": lambda variant: _free_registry(),
    "many": lambda variant: _many_registry(),
    "nesting": lambda variant: _nesting_registry(),
    "two_workflows": lambda variant: _two_workflows_registry(),
    "review_changes": lambda variant: default_registry(),
}


def _normalize(value: Any, root_texts: List[str], run_id: Optional[str]) -> Any:
    if isinstance(value, dict):
        return {key: _normalize(item, root_texts, run_id) for key, item in value.items()}
    if isinstance(value, list):
        return [_normalize(item, root_texts, run_id) for item in value]
    if isinstance(value, str):
        text = value
        for candidate in root_texts:
            if candidate:
                text = text.replace(candidate, "<root>")
        if run_id:
            text = text.replace(run_id, "<run_id>")
        return text
    return value


def _run_one(spec: Dict[str, Any], run_spec: Dict[str, Any], root: Path, root_texts: List[str], previous_run_id: Optional[str]) -> Dict[str, Any]:
    emitter = Emitter()
    registry = TEMPLATES[spec["template"]](run_spec.get("variant"))
    runner = ScenarioRunner(
        run_spec.get("runner_mode", "queue"),
        run_spec.get("answers"),
        run_spec.get("tokens", 7),
    )
    should_stop = (lambda: True) if run_spec.get("stop") else None
    runtime = WorkflowRuntime(
        runner=runner,
        registry=registry,
        base_dir=str(root),
        emitter=emitter,
        should_stop=should_stop,
    )
    name = run_spec.get("name", spec.get("workflow_name", "sample"))
    args = run_spec.get("args")
    resume = previous_run_id if run_spec.get("resume") == "previous" else None
    entry: Dict[str, Any] = {}
    entry["request"] = {
        "name": name,
        "args": args,
        "variant": run_spec.get("variant"),
        "resume": "previous" if run_spec.get("resume") == "previous" else None,
        "runner_mode": run_spec.get("runner_mode", "queue"),
        "answers": run_spec.get("answers", []),
        "tokens": run_spec.get("tokens", 7),
        "stop": bool(run_spec.get("stop")),
    }
    run_id = previous_run_id
    try:
        if spec.get("agent_cap") is not None:
            with patch("agent.workflows.primitives.AGENT_CAP", spec["agent_cap"]):
                payload = runtime.run(name, args, resume)
        else:
            payload = runtime.run(name, args, resume)
        run_id = payload["run_id"]
        entry["payload"] = _normalize(payload, root_texts, run_id)
        directory = workflow_directory(str(root))
        entry["files"] = {
            suffix: (directory / f"{run_id}{suffix}").exists()
            for suffix in (".json", ".journal.jsonl", ".output.json")
        }
        snapshot = json.loads((directory / f"{run_id}.json").read_text(encoding="utf-8"))
        snapshot = _normalize(snapshot, root_texts, run_id)
        if spec.get("sort_events"):
            snapshot["task"]["progress"] = sorted(
                snapshot["task"]["progress"],
                key=lambda item: json.dumps(item, sort_keys=True, ensure_ascii=False),
            )
        entry["snapshot"] = snapshot
    except WorkflowInputError as exc:
        entry["error"] = {
            "message": str(exc),
            "reason": exc.reason,
            "type": type(exc).__name__,
        }
    except Exception as exc:  # noqa: BLE001 - the exception is the fixture
        entry["error"] = {
            "message": str(exc),
            "reason": getattr(exc, "reason", None),
            "type": type(exc).__name__,
        }
    events = _normalize(emitter.events, root_texts, run_id)
    if spec.get("sort_events"):
        events = sorted(events, key=lambda event: json.dumps(event, sort_keys=True, ensure_ascii=False))
    entry["events"] = events
    calls = _normalize(copy.deepcopy(runner.calls), root_texts, run_id)
    entry["calls"] = sorted(
        calls, key=lambda call: ((call.get("label") or ""), call["prompt"])
    )
    if run_spec.get("record_call_labels"):
        entry["call_labels"] = [call.get("label") for call in runner.calls]
    entry["run_id"] = run_id
    return entry


def run_scenario(spec: Dict[str, Any]) -> Dict[str, Any]:
    root = Path(tempfile.mkdtemp(prefix="ngy-wf-"))
    resolved = root.resolve()
    root_texts: List[str] = []
    for candidate in (str(root), str(resolved), root.as_posix(), resolved.as_posix()):
        if candidate not in root_texts:
            root_texts.append(candidate)
    record: Dict[str, Any] = {
        "name": spec["name"],
        "template": spec["template"],
        "sort_events": bool(spec.get("sort_events")),
        "workflow_name": spec.get("workflow_name", "sample"),
        "agent_cap": spec.get("agent_cap"),
        "runs": [],
    }
    previous_run_id: Optional[str] = None
    try:
        for run_spec in spec["runs"]:
            entry = _run_one(spec, run_spec, root, root_texts, previous_run_id)
            if entry.get("run_id"):
                previous_run_id = entry["run_id"]
            entry.pop("run_id", None)
            record["runs"].append(entry)
        record["workflow_directory_exists"] = workflow_directory(str(root)).exists()
    finally:
        shutil.rmtree(root, ignore_errors=True)
    return record


def scenario_specs() -> List[Dict[str, Any]]:
    findings_one = {
        "value": {"findings": [{"title": "bug", "severity": "high"}]},
        "tokens": 7,
    }
    return [
        {
            "name": "one_call",
            "template": "single_agent",
            "runs": [
                {"args": {"text": "the diff"}, "answers": [findings_one]},
            ],
        },
        {
            "name": "unknown_workflow",
            "template": "single_agent",
            "runs": [{"name": "no-such-workflow", "args": None, "answers": []}],
        },
        {
            "name": "resume_unchanged",
            "template": "single_agent",
            "runs": [
                {"args": {"text": "the diff"}, "answers": [findings_one]},
                {"args": None, "resume": "previous", "answers": []},
            ],
        },
        {
            "name": "resume_args_mismatch",
            "template": "single_agent",
            "runs": [
                {"args": {"text": "the diff"}, "answers": [findings_one]},
                {"args": {"text": "something else"}, "resume": "previous", "answers": []},
            ],
        },
        {
            "name": "resume_other_workflow",
            "template": "two_workflows",
            "runs": [
                {"name": "first", "args": {}, "answers": []},
                {"name": "second", "args": None, "resume": "previous", "answers": []},
            ],
        },
        {
            "name": "changed_prompt",
            "template": "pair",
            "workflow_name": "pair",
            "runs": [
                {
                    "variant": "original",
                    "args": {},
                    "runner_mode": "echo_label_prompt",
                    "record_call_labels": True,
                },
                {
                    "variant": "changed",
                    "args": None,
                    "resume": "previous",
                    "runner_mode": "echo_label_prompt",
                    "record_call_labels": True,
                },
            ],
        },
        {
            "name": "pipeline_order",
            "template": "pipeline",
            "workflow_name": "pipe",
            "runs": [{"args": {}, "answers": []}],
        },
        {
            "name": "parallel_barrier",
            "template": "parallel",
            "workflow_name": "fan",
            "runs": [{"args": {}, "answers": []}],
        },
        {
            "name": "schema_retry_then_ok",
            "template": "single_agent",
            "runs": [
                {
                    "args": {"text": "x"},
                    "answers": [
                        {"value": "not json at all", "tokens": 7},
                        {
                            "value": {
                                "findings": [{"title": "real", "severity": "high"}]
                            },
                            "tokens": 7,
                        },
                    ],
                }
            ],
        },
        {
            "name": "schema_retry_fails",
            "template": "single_agent",
            "runs": [
                {
                    "args": {"text": "x"},
                    "answers": [
                        {"value": "still not json", "tokens": 7},
                        {"value": "still not json", "tokens": 7},
                    ],
                }
            ],
        },
        {
            "name": "stop_requested",
            "template": "single_agent",
            "runs": [
                {"args": {"text": "x"}, "stop": True, "answers": []},
            ],
        },
        {
            "name": "budget_exceeded",
            "template": "single_agent",
            "runs": [
                {
                    "args": {"text": "x", "budget": 10},
                    "answers": [{"value": {"findings": []}, "tokens": 50}],
                }
            ],
        },
        {
            "name": "agent_cap",
            "template": "many",
            "workflow_name": "many",
            "agent_cap": 2,
            "runs": [{"args": {}, "runner_mode": "echo_ok_label"}],
        },
        {
            "name": "nesting",
            "template": "nesting",
            "workflow_name": "outer",
            "runs": [{"args": {}, "answers": []}],
        },
        {
            "name": "negative_budget_unstarted",
            "template": "single_agent",
            "runs": [{"args": {"text": "x", "budget": -1}, "answers": []}],
        },
        {
            "name": "free_form",
            "template": "free",
            "workflow_name": "free",
            "runs": [
                {
                    "args": {},
                    "answers": [{"value": {"a": 1}, "tokens": 3}],
                }
            ],
        },
        {
            "name": "review_changes",
            "template": "review_changes",
            "workflow_name": "review-changes",
            "sort_events": True,
            "runs": [
                {
                    "args": {"changes": "query = f'SELECT ...'"},
                    "runner_mode": "review",
                }
            ],
        },
        {
            "name": "review_changes_no_context",
            "template": "review_changes",
            "workflow_name": "review-changes",
            "sort_events": True,
            "runs": [{"args": {}, "runner_mode": "review_empty"}],
        },
        {
            "name": "review_changes_invalid",
            "template": "review_changes",
            "workflow_name": "review-changes",
            "runs": [{"args": {"changes": 7}, "answers": []}],
        },
    ]


def lock_cases() -> Dict[str, Any]:
    root = Path(tempfile.mkdtemp(prefix="ngy-wf-lock-"))
    try:
        directory = workflow_directory(str(root))
        directory.mkdir(parents=True, exist_ok=True)
        run_id = "wf_sample_0123456789abcdef"
        result: Dict[str, Any] = {"run_id": run_id}
        with run_lock(run_id, directory):
            try:
                with run_lock(run_id, directory):
                    result["nested"] = {"value": None}
            except WorkflowInputError as exc:
                result["nested"] = {
                    "error": str(exc),
                    "reason": exc.reason,
                    "type": type(exc).__name__,
                }
        with run_lock(run_id, directory):
            result["reacquired"] = True
        return result
    finally:
        shutil.rmtree(root, ignore_errors=True)
