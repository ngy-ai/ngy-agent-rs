"""Capture ``workflow`` engine, tool and runner behavior from the real Python code.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_workflow.py

Every expected value comes from the source's own modules: ``parse_meta`` and the
registry failures, ``SimpleJsonSchema`` / ``parse_json_document``, the journal
``call_key`` hash, ``Budget`` arithmetic, the tool contract
(``make_workflow_tool``), ``ProviderAgentRunner`` with a recording fake provider,
the workflow runtime scenarios in ``workflow_scenarios.py`` (with a scripted
runner in place of the model), the real ``run_lock`` and the builtin
``review-changes`` workflow. Only the run id (``<run_id>``), the temporary root
(``<root>``) and the two concurrency-dependent orderings are normalized.
"""

from __future__ import annotations

import copy
import json
import math
import os
import sys
from pathlib import Path
from types import SimpleNamespace
from typing import Any, Callable, Dict, List

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
sys.path.insert(0, str(HERE))
os.chdir(PYROOT)

from agent.agent_loop.workflow import (  # noqa: E402
    WORKFLOW_AGENT_SYSTEM_PROMPT,
    ProviderAgentRunner,
)
from agent.tools.workflow import (  # noqa: E402
    NO_RUNNER_TEXT,
    WORKFLOW_DESCRIPTION,
    WORKFLOW_PARAMETERS,
    make_workflow_tool,
)
from agent.workflows import (  # noqa: E402
    Budget,
    SimpleJsonSchema,
    WorkflowRegistry,
    parse_json_document,
    parse_meta,
)
from agent.workflows.builtin import default_registry  # noqa: E402
from agent.workflows.journal import call_key  # noqa: E402
from agent.workflows.meta import MAX_PHASES, WorkflowMeta  # noqa: E402
from agent.workflows.primitives import AGENT_CAP, CONCURRENCY  # noqa: E402
from agent.workflows.registry import SavedWorkflow  # noqa: E402

from workflow_scenarios import (  # noqa: E402
    FINDINGS,
    VERDICT,
    lock_cases,
    run_scenario,
    scenario_specs,
)


def outcome_of(call: Callable[[], Any]) -> Dict[str, Any]:
    try:
        value = call()
    except Exception as exc:  # noqa: BLE001 - the exception is the fixture
        return {
            "error": str(exc),
            "type": type(exc).__name__,
            "reason": getattr(exc, "reason", None),
        }
    return {"value": value}


def meta_cases() -> List[Dict[str, Any]]:
    raw_values: List[Any] = [
        {"name": "ok", "description": "one"},
        {"name": "a.b_c-D9", "description": "  padded  ", "phases": [" Review ", "Verify"]},
        {"name": "ok", "description": "x", "phases": []},
        {"name": "ok", "description": "x", "phases": None},
        {"name": "bad name", "description": "x"},
        {"name": "-lead", "description": "x"},
        {"name": "", "description": "x"},
        {"name": "a" * 65, "description": "x"},
        {"name": "a" * 64, "description": "x"},
        {"description": "x"},
        {"name": "ok"},
        {"name": "ok", "description": "   "},
        {"name": "ok", "description": 5},
        {"name": "ok", "description": "x", "phases": "Review"},
        {"name": "ok", "description": "x", "phases": ["ok", ""]},
        {"name": "ok", "description": "x", "phases": ["ok", 7]},
        {"name": "ok", "description": "x", "phases": ["p"] * 33},
        {"name": "ok", "description": "x", "phases": ["p"] * 32},
        "not a mapping",
        ["not", "a", "mapping"],
        None,
    ]
    cases = []
    for raw in raw_values:
        outcome = outcome_of(lambda raw=raw: parse_meta(raw).to_dict())
        cases.append({"raw": raw, "outcome": outcome})
    return cases


def registry_cases() -> Dict[str, Any]:
    registry = WorkflowRegistry()

    async def script(ctx: Any, args: Dict[str, Any]) -> Dict[str, Any]:
        return {"ok": True}

    registry.register({"name": "sample", "description": "one audit step"}, script)
    calls = []
    for name in ["", "   ", "missing", " sample ", "sample"]:
        calls.append(
            {
                "input": name,
                "outcome": outcome_of(lambda name=name: registry.get(name).name),
            }
        )
    duplicate = outcome_of(
        lambda: registry.register({"name": "sample", "description": "again"}, script)
    )
    blank = outcome_of(
        lambda: registry.add(
            SavedWorkflow(meta=WorkflowMeta(name="", description="x"), script=script)
        )
    )
    return {
        "default_names": list(default_registry().names()),
        "default_catalog": [meta.to_dict() for meta in default_registry().catalog().values()],
        "get": calls,
        "duplicate": duplicate,
        "blank_add": blank,
    }


def schema_cases() -> List[Dict[str, Any]]:
    pairs = [
        ({}, {"anything": True}),
        ({"enum": ["high", "medium", "low"]}, "high"),
        ({"enum": ["high", "medium", "low"]}, "critical"),
        ({"type": "object"}, [1, 2]),
        ({"type": "object", "required": ["a", "b"]}, {"a": 1}),
        (
            {"type": "object", "properties": {"a": {"type": "string"}}},
            {"a": 5},
        ),
        ({"type": "array"}, {}),
        ({"type": "array", "items": {"type": "integer"}}, [1, "x"]),
        ({"type": "string"}, "ok"),
        ({"type": "string"}, 5),
        ({"type": "boolean"}, True),
        ({"type": "boolean"}, "true"),
        ({"type": "integer"}, 5),
        ({"type": "integer"}, 5.0),
        ({"type": "integer"}, True),
        ({"type": "integer"}, "5"),
        ({"type": "number"}, 5),
        ({"type": "number"}, 5.5),
        ({"type": "number"}, True),
        ({"type": "number"}, "5"),
        (
            {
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
                                "severity": {
                                    "type": "string",
                                    "enum": ["high", "medium", "low"],
                                },
                            },
                        },
                    }
                },
            },
            {"findings": [{"title": "bug", "severity": "critical"}]},
        ),
        (FINDINGS, {"findings": [{"title": "bug", "severity": "high"}]}),
        (VERDICT, {"isReal": "yes", "reason": "ok"}),
    ]
    cases = []
    for schema, value in pairs:
        ok, error = SimpleJsonSchema(schema).validate(copy.deepcopy(value))
        cases.append({"schema": schema, "value": value, "ok": ok, "error": error})
    return cases


def parse_cases() -> List[Dict[str, Any]]:
    texts = [
        "",
        "   ",
        '{"a": 1}',
        '```json\n{"a": 1}\n```',
        "```\n[1, 2]\n```",
        'prefix {"a": 1} suffix',
        "Here:\n[1, 2]",
        'bad { nope } then {"ok": true}',
        "no json here",
        '{"a": 1',
        '```\n{"a": 1}',
    ]
    cases = []
    for text in texts:
        try:
            value = parse_json_document(text)
            cases.append({"text": text, "value": value})
        except ValueError as exc:
            cases.append({"text": text, "error": str(exc)})
    return cases


def key_cases() -> List[Dict[str, Any]]:
    entries = [
        ("agent", "audit", "audit the diff", None),
        ("agent", "audit", "audit the diff", FINDINGS),
        ("agent", "verify:security:SQL injection", "verify", VERDICT),
        ("agent", "a", "prompt", {"type": "object", "required": ["x"], "properties": {"x": {"type": "string"}}}),
        ("agent", "中文标签", "prompt ünïcode", {"enum": ["é", "中"]}),
        ("other", "label", "prompt", {"b": 1, "a": 2}),
    ]
    return [
        {
            "kind": kind,
            "label": label,
            "prompt": prompt,
            "schema": schema,
            "key": call_key(kind, label, prompt, schema),
        }
        for kind, label, prompt, schema in entries
    ]


def budget_cases() -> Dict[str, Any]:
    construction = []
    for total in [None, 0, 3, -1, 1.5, True, "3"]:
        outcome = outcome_of(lambda total=total: Budget(total).total)
        construction.append({"input": total, "outcome": outcome})
    operations = []
    scripts = [
        (None, []),
        (10, [3, 7]),
        (10, [3, 8]),
        (10, [50]),
        (0, []),
        (0, [1]),
        (None, [5, 6]),
    ]
    for total, additions in scripts:
        budget = Budget(total)
        error = None
        for count in additions:
            try:
                budget.add(count)
            except Exception as exc:  # noqa: BLE001 - the exception is the fixture
                error = str(exc)
                break
        remaining = budget.remaining()
        operations.append(
            {
                "total": total,
                "additions": additions,
                "error": error,
                "spent": budget.spent(),
                "remaining": "inf" if math.isinf(remaining) else remaining,
            }
        )
    return {"construction": construction, "operations": operations}


def tool_cases() -> Dict[str, Any]:
    calls: List[Dict[str, Any]] = []

    def runner(name: str, args: Any, resume: Any) -> Dict[str, Any]:
        calls.append({"name": name, "args": args, "resume": resume})
        return {"status": "completed", "result": {"ok": True}}

    inputs = [
        ("no_runner_simple", {"name": "review-changes"}, False),
        (
            "no_runner_args",
            {"name": "review-changes", "args": {"changes": "x"}},
            False,
        ),
        (
            "valid_stripped",
            {
                "name": " review-changes ",
                "args": {"changes": "diff"},
                "resume_from_run_id": " wf_x_0123456789abcdef ",
            },
            True,
        ),
        ("blank_resume_is_none", {"name": "review-changes", "resume_from_run_id": "   "}, True),
        ("blank_name", {"name": "  "}, True),
        ("missing_name", {}, True),
        ("none_name", {"name": None}, True),
        ("number_name", {"name": 5}, True),
        ("args_list", {"name": "review-changes", "args": ["not", "an", "object"]}, True),
        ("args_string", {"name": "review-changes", "args": "x"}, True),
        ("resume_number", {"name": "review-changes", "resume_from_run_id": 42}, True),
        (
            "unknown_kwarg",
            {"name": "review-changes", "extra": 1},
            True,
        ),
        ("nulls_allowed", {"name": "review-changes", "args": None, "resume_from_run_id": None}, True),
    ]
    cases = []
    for label, arguments, with_runner in inputs:
        calls.clear()
        tool = make_workflow_tool(runner if with_runner else None)
        outcome = outcome_of(lambda arguments=arguments, tool=tool: tool(**arguments))
        cases.append(
            {
                "name": label,
                "arguments": arguments,
                "with_runner": with_runner,
                "outcome": outcome,
                "calls": copy.deepcopy(calls),
            }
        )
    return {
        "description": WORKFLOW_DESCRIPTION,
        "parameters": WORKFLOW_PARAMETERS,
        "no_runner_text": NO_RUNNER_TEXT,
        "cases": cases,
    }


class RecordingProvider:
    """Mimics the OpenAI-shaped provider the workflow agent runner talks to."""

    wire_compatible_with_openai = True
    supports_streaming = False

    def __init__(self, content: str, usage: Any = None) -> None:
        self.config = SimpleNamespace(provider_protocol="openai", model="fake-model")
        self.calls: List[Dict[str, Any]] = []
        self._content = content
        self._usage = usage

    def build_request_payload(self, messages: Any, tools: Any = None, **kwargs: Any) -> Dict[str, Any]:
        self.calls.append(
            {
                "messages": copy.deepcopy(messages),
                "tools": copy.deepcopy(tools),
                "kwargs": copy.deepcopy(kwargs),
            }
        )
        return {"messages": messages, "tools": tools or []}

    def chat_completion(self, messages: Any = None, tools: Any = None, **kwargs: Any) -> Any:
        usage = None
        if isinstance(self._usage, dict):
            usage = SimpleNamespace(**self._usage)
        return SimpleNamespace(
            choices=[
                SimpleNamespace(
                    message=SimpleNamespace(role="assistant", content=self._content),
                    finish_reason="stop",
                )
            ],
            usage=usage,
        )


def provider_cases() -> List[Dict[str, Any]]:
    specs = [
        ("plain_ok", "hello", None, "hello", {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}),
        (
            "schema_ok",
            "Review this change context for correctness",
            FINDINGS,
            json.dumps({"findings": [{"title": "SQL injection", "severity": "high"}]}),
            {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15},
        ),
        ("schema_not_json", "Adversarially verify", VERDICT, "not json at all", None),
        (
            "schema_fenced",
            "p",
            VERDICT,
            '```json\n{"isReal": true, "reason": "ok"}\n```',
            None,
        ),
        ("usage_input_output", "hello", None, "hi", {"input_tokens": 4, "output_tokens": 3}),
        ("usage_bool_ignored", "hello", None, "hi", {"prompt_tokens": True, "completion_tokens": 3}),
        ("usage_missing", "hello", None, "hi", None),
    ]
    cases = []
    for name, prompt, schema, content, usage in specs:
        provider = RecordingProvider(content, usage)
        runner = ProviderAgentRunner(provider)
        try:
            out = runner.run(prompt, schema=schema)
            outcome: Dict[str, Any] = {"value": out.value, "tokens": out.tokens}
        except Exception as exc:  # noqa: BLE001 - the exception is the fixture
            outcome = {"error": str(exc), "type": type(exc).__name__}
        cases.append(
            {
                "name": name,
                "prompt": prompt,
                "schema": schema,
                "content": content,
                "usage": usage,
                "outcome": outcome,
                "calls": provider.calls,
            }
        )
    return cases


def main() -> None:
    data = {
        "_source": "agent/workflows/*.py + agent/agent_loop/workflow.py + agent/tools/workflow/*.py",
        "system_prompt": WORKFLOW_AGENT_SYSTEM_PROMPT,
        "limits": {
            "agent_cap": AGENT_CAP,
            "concurrency": CONCURRENCY,
            "max_phases": MAX_PHASES,
        },
        "meta_cases": meta_cases(),
        "registry_cases": registry_cases(),
        "schema_cases": schema_cases(),
        "parse_cases": parse_cases(),
        "key_cases": key_cases(),
        "budget_cases": budget_cases(),
        "tool": tool_cases(),
        "provider_cases": provider_cases(),
        "lock": lock_cases(),
        "scenarios": [run_scenario(spec) for spec in scenario_specs()],
    }
    text = json.dumps(data, ensure_ascii=False, indent=1)
    (HERE / "workflow.json").write_text(text, encoding="utf-8")
    print("wrote workflow.json", len(text), "bytes")


if __name__ == "__main__":
    main()
