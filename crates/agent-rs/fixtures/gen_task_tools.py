"""Capture the six ``task_*`` tools through the real Python tool registry.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_task_tools.py

The registry is bound to ``TaskBoard(MemoryBoardStore(), ...)`` so no database is
needed, but every validation, refusal, render sentence and derived board state
comes from the source handlers themselves. Random task ids are replaced by
``task_1``, ``task_2`` ... in creation order and timestamps by ``<stamp>``,
because both are generated per run.
"""

from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path
from typing import Any, Dict, List

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.registry import ToolRegistry  # noqa: E402
from agent.tools.task_store import MemoryBoardStore, TaskBoard  # noqa: E402

TIMESTAMP = re.compile(
    r"\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:[+-]\d{2}:\d{2})?"
)


def json_safe(value: Any) -> Any:
    return json.loads(json.dumps(value, ensure_ascii=False, default=str))


def replace_string(text: str, r2p: Dict[str, str]) -> str:
    for real, placeholder in sorted(r2p.items(), key=lambda pair: -len(pair[0])):
        text = text.replace(real, placeholder)
    return TIMESTAMP.sub("<stamp>", text)


def normalize(value: Any, r2p: Dict[str, str]) -> Any:
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if key in ("created_at", "updated_at"):
                out[key] = "<stamp>"
            else:
                out[key] = normalize(item, r2p)
        return out
    if isinstance(value, list):
        return [normalize(item, r2p) for item in value]
    if isinstance(value, str):
        return replace_string(value, r2p)
    return value


def substitute(value: Any, p2r: Dict[str, str]) -> Any:
    if isinstance(value, dict):
        return {key: substitute(item, p2r) for key, item in value.items()}
    if isinstance(value, list):
        return [substitute(item, p2r) for item in value]
    if isinstance(value, str):
        for placeholder, real in sorted(p2r.items(), key=lambda pair: -len(pair[0])):
            value = value.replace(placeholder, real)
        return value
    return value


class Recorder:
    def __init__(
        self,
        store: MemoryBoardStore | None = None,
        board_id: str = "workspace:ws1",
        owner: str = "session-1",
    ) -> None:
        self.store = store if store is not None else MemoryBoardStore()
        self.board_id = board_id
        self.owner = owner
        self.registry = ToolRegistry(task_board=self.task_board())
        self.p2r: Dict[str, str] = {}
        self.r2p: Dict[str, str] = {}
        self.steps: List[Dict[str, Any]] = []

    def task_board(self) -> TaskBoard:
        return TaskBoard(self.store, self.board_id, self.owner)

    def switch_owner(self, owner: str) -> None:
        self.owner = owner
        self.registry = ToolRegistry(task_board=self.task_board())

    def call(self, name: str, args: Dict[str, Any]) -> Any:
        real_args = substitute(args, self.p2r)
        outcome = self.registry.execute_tool(name, real_args)
        details = json_safe(outcome.details)
        if name == "task_create" and details.get("success"):
            real_id = details["task"]["task_id"]
            placeholder = f"task_{len(self.r2p) + 1}"
            self.r2p[real_id] = placeholder
            self.p2r[placeholder] = real_id
        normalized_args = normalize(real_args, self.r2p)
        normalized_outcome = normalize(
            {"model_text": outcome.model_text, "details": details}, self.r2p
        )
        self.steps.append(
            {
                "tool": name,
                "owner": self.owner,
                "args": normalized_args,
                "outcome": normalized_outcome,
            }
        )
        return outcome


def main() -> None:
    flow_recorder = Recorder()
    flow = flow_recorder
    flow.call("task_list", {})
    flow.call(
        "task_create",
        {"subject": "setup schema", "description": "tables first"},
    )
    flow.call("task_create", {"subject": "create API endpoints"})
    flow.call(
        "task_create",
        {"subject": "write tests", "description": "cover the schema"},
    )
    flow.call("task_update", {"task_id": "task_2", "add_blocked_by": ["task_1"]})
    flow.call("task_update", {"task_id": "task_3", "add_blocked_by": ["task_2"]})
    flow.call("task_update", {"task_id": "task_3", "add_blocked_by": ["task_1"]})
    flow.call("task_update", {"task_id": "task_3", "add_blocked_by": ["task_1"]})
    flow.call("task_update", {"task_id": "task_1", "add_blocked_by": ["task_3"]})
    flow.call("task_update", {"task_id": "task_3", "add_blocked_by": ["task_99"]})
    flow.call("task_get", {"task_id": "task_3"})
    flow.call("task_list", {})
    flow.call("task_claim", {"task_id": "task_3"})
    flow.call("task_claim", {"task_id": "task_1"})
    flow.call("task_complete", {"task_id": "task_1"})
    flow.call("task_claim", {"task_id": "task_2"})
    flow.call("task_complete", {"task_id": "task_2"})
    flow.call("task_claim", {"task_id": "task_3"})
    flow.call("task_complete", {"task_id": "task_3"})
    flow.call("task_list", {})

    error_recorder = Recorder()
    errors = error_recorder
    errors.call("task_create", {"subject": "   "})
    errors.call("task_create", {"subject": "x" * 201})
    errors.call("task_create", {"subject": "ok", "description": "x" * 4001})
    errors.call(
        "task_create",
        {"subject": "one", "description": "first"},
    )
    errors.call("task_update", {"task_id": "task_1", "add_blocked_by": []})
    errors.call("task_update", {"task_id": "task_1", "add_blocked_by": "task_1"})
    errors.call("task_update", {"task_id": "task_1", "add_blocked_by": ["task_1"]})
    errors.call("task_update", {"task_id": "task_missing", "add_blocked_by": ["task_1"]})
    errors.call("task_get", {"task_id": "task_missing"})
    errors.call("task_get", {"task_id": ""})
    errors.call("task_claim", {"task_id": "task_missing"})
    errors.call("task_claim", {"task_id": ""})
    errors.call("task_complete", {"task_id": "task_missing"})
    errors.call("task_complete", {"task_id": ""})
    errors.call("task_complete", {"task_id": "task_1"})

    shared = MemoryBoardStore()
    owner_recorder = Recorder(shared, "workspace:ws1", "session-1")
    owner = owner_recorder
    owner.call("task_create", {"subject": "shared work"})
    owner.call("task_claim", {"task_id": "task_1"})
    owner.switch_owner("session-2")
    owner.call("task_list", {})
    owner.call("task_get", {"task_id": "task_1"})
    owner.call("task_claim", {"task_id": "task_1"})
    owner.call("task_complete", {"task_id": "task_1"})

    payload = {
        "_source": "ToolRegistry(task_board=TaskBoard(MemoryBoardStore(), ...))",
        "scenarios": [
            {"label": "board_flow", "steps": flow.steps},
            {"label": "validation_and_missing", "steps": errors.steps},
            {"label": "owner_mismatch", "steps": owner.steps},
        ],
    }
    text = json.dumps(payload, ensure_ascii=False, indent=2)
    (HERE / "task_tools.json").write_text(text, encoding="utf-8")
    print("wrote task_tools.json", len(text))


if __name__ == "__main__":
    main()
