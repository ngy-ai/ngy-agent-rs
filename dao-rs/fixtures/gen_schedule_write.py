"""Dump what the scheduled-task **write** routes accept and reject.

The read half is already pinned by `gen_schedules.py`. This half is about the
rules that live in `routes/schedule_api.py` rather than in the DAO: cron
whitespace collapsing, prompt trimming and its 8000-character ceiling, the
default name derived from the prompt, the existence checks for agent / model /
workspace, and the permission-mode spelling. None of those are SQL, so a
row-count fixture would miss them entirely.

Each case runs the **real route coroutine** against a fresh temporary database,
with `state.monitor_store` pointed at it. That means an accepted case produces
the row the store really wrote (`_schedule_response`), and a rejected one
produces the real `HTTPException` status and detail, character for character.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_schedule_write.py
"""

from __future__ import annotations

import asyncio
import json
import sys
import tempfile
from datetime import UTC, datetime
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi import HTTPException  # noqa: E402

from commons import state  # noqa: E402
from commons.schemas.schedules import (  # noqa: E402
    ScheduleCreateRequest,
    ScheduleUpdateRequest,
)
from dao.store import _SqliteTaskStore  # noqa: E402
from routes import schedule_api  # noqa: E402

OUT = Path(__file__).with_name("schedule_write.json")

# The fixture's world: one default agent, one extra agent, two models, two
# workspaces. Enough to tell "known" from "unknown" without turning this into an
# agent fixture as well.
AGENTS = [("build", "Build"), ("review", "Review")]
MODELS = [("model-a", "Model A"), ("model-b", "Model B")]
WORKSPACES = [("ws-a", "Workspace A", "E:/ws/a"), ("ws-b", "Workspace B", "E:/ws/b")]

# Recorded fields of an accepted schedule. Timestamps are omitted on purpose:
# every case runs at a different moment, and the row's clock is not what these
# rules decide. `last_fired` is included because create must leave it NULL.
FIELDS = (
    "name",
    "cron",
    "prompt",
    "agent_id",
    "model_id",
    "workspace_id",
    "permission_mode",
    "enabled",
    "recurring",
)


def fresh_store(directory: Path) -> _SqliteTaskStore:
    """A new database with the real schema and the fixture's reference rows."""
    store = _SqliteTaskStore(directory / "monitor_tasks.db")
    now = datetime.now(UTC).isoformat()
    with store._lock:
        for agent_id, name in AGENTS:
            store._conn.execute(
                "INSERT OR REPLACE INTO agents (agent_id, name, created_at, updated_at)"
                " VALUES (?, ?, ?, ?)",
                (agent_id, name, now, now),
            )
        for model_id, name in MODELS:
            store._conn.execute(
                "INSERT OR REPLACE INTO models (model_id, name, provider_id, created_at, updated_at)"
                " VALUES (?, ?, 'provider-a', ?, ?)",
                (model_id, name, now, now),
            )
        for workspace_id, name, root in WORKSPACES:
            store._conn.execute(
                "INSERT OR REPLACE INTO workspaces (workspace_id, name, root_path, created_at, updated_at)"
                " VALUES (?, ?, ?, ?, ?)",
                (workspace_id, name, root, now, now),
            )
        store._conn.commit()
    return store


def schedule_fields(schedule) -> dict:
    return {field: getattr(schedule, field) for field in FIELDS}


def outcome(callable_) -> dict:
    """Run a route coroutine, turning its two outcomes into one shape."""
    try:
        value = asyncio.run(callable_())
    except HTTPException as error:
        return {"ok": False, "status": error.status_code, "detail": error.detail}
    return {"ok": True, "value": recorded(value)}


def recorded(value) -> dict:
    """What the route answered, reduced to the fields the port must match."""
    if isinstance(value, dict):
        return value
    return schedule_fields(value)


def case_create(payload: dict) -> dict:
    return outcome(lambda: schedule_api.create_schedule(ScheduleCreateRequest(**payload)))


def case_update(base: dict, changes: dict) -> dict:
    created = asyncio.run(schedule_api.create_schedule(ScheduleCreateRequest(**base)))
    return outcome(
        lambda: schedule_api.update_schedule(created.schedule_id, ScheduleUpdateRequest(**changes))
    )


def case_delete(base: dict) -> dict:
    created = asyncio.run(schedule_api.create_schedule(ScheduleCreateRequest(**base)))
    first = outcome(lambda: schedule_api.delete_schedule(created.schedule_id))
    second = outcome(lambda: schedule_api.delete_schedule(created.schedule_id))
    return {"first": first, "second": second, "rows_left": None}


BASE = {"cron": "0 9 * * *", "prompt": "汇总昨天的提交"}


def run() -> dict:
    cases: list[dict] = []

    def add(op: str, label: str, expected: dict, **extra) -> None:
        cases.append({"op": op, "label": label, "expected": expected, **extra})

    def create_case(payload: dict, label: str) -> None:
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
            state.monitor_store = fresh_store(Path(directory))
            try:
                result = case_create(payload)
            finally:
                state.monitor_store._conn.close()
        add("create", label, result, payload=payload)

    # ---------------------------------------------------------------- accepted
    create_case(BASE, "name derives from the prompt")
    create_case({**BASE, "name": "  每日汇总  "}, "name is trimmed, not derived")
    create_case({**BASE, "name": "   "}, "blank name derives")
    create_case({**BASE, "cron": "  0   9  *  *  *  "}, "cron whitespace collapses")
    create_case({**BASE, "prompt": "  汇总昨天的提交  "}, "prompt is trimmed")
    create_case({**BASE, "agent_id": "review"}, "known agent is kept")
    create_case({**BASE, "agent_id": "  "}, "blank agent falls back to build")
    create_case({**BASE, "agent_id": None}, "null agent falls back to build")
    create_case({**BASE, "model_id": "model-a"}, "known model is kept")
    create_case({**BASE, "model_id": "  "}, "blank model becomes null")
    create_case({**BASE, "workspace_id": "ws-a"}, "known workspace is kept")
    create_case({**BASE, "workspace_id": ""}, "empty workspace becomes null")
    create_case({**BASE, "permission_mode": " AUTO-APPROVE "}, "permission mode normalises")
    create_case({**BASE, "permission_mode": ""}, "empty permission mode stays empty")
    create_case({**BASE, "permission_mode": None}, "null permission mode stays empty")
    create_case({**BASE, "enabled": False}, "created paused")
    create_case({**BASE, "recurring": False}, "created single-shot")

    # A prompt of exactly the ceiling is accepted, one over is refused: the
    # boundary is the interesting part, not "very long".
    long_ok = "字" * 8000
    create_case({**BASE, "prompt": long_ok}, "prompt at the 8000-character ceiling")
    long_over = "字" * 8001
    create_case({**BASE, "prompt": long_over}, "prompt one character over the ceiling")

    # ---------------------------------------------------------------- rejected
    create_case({**BASE, "cron": "0 9 * *"}, "cron with four fields")
    create_case({**BASE, "cron": "0 9 0 * *"}, "cron with an out-of-range day")
    create_case({**BASE, "cron": "   "}, "cron with only whitespace")
    # An empty prompt never reaches the route: `ScheduleCreateRequest.prompt` is
    # `min_length=1`, so pydantic answers 422 first. The whitespace-only case below
    # is the one that exercises `_checked_prompt`'s own emptiness test.
    create_case({**BASE, "prompt": "   "}, "whitespace-only prompt")
    create_case({**BASE, "agent_id": "nope"}, "unknown agent")
    create_case({**BASE, "model_id": "nope"}, "unknown model")
    create_case({**BASE, "workspace_id": "nope"}, "unknown workspace")
    create_case({**BASE, "permission_mode": "sometimes"}, "unknown permission mode")

    # ------------------------------------------------------------------ update
    def update_case(changes: dict, label: str) -> None:
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
            state.monitor_store = fresh_store(Path(directory))
            try:
                result = case_update(BASE, changes)
            finally:
                state.monitor_store._conn.close()
        add("update", label, result, base=BASE, changes=changes)

    update_case({"enabled": False}, "pause writes the flag")
    update_case({"enabled": True}, "enable writes the flag")
    update_case({"cron": "*/5 * * * *"}, "cron is validated and rewritten")
    update_case({"cron": "  30   7   *   *   1-5 "}, "cron whitespace collapses on update")
    update_case({"prompt": "新的提示词"}, "prompt is trimmed and rewritten")
    update_case({"name": "  新名字  "}, "name is trimmed")
    update_case({"name": "   "}, "blank name re-derives from the stored prompt")
    update_case({"agent_id": "review"}, "agent changes")
    update_case({"model_id": None}, "explicit null detaches the model")
    update_case({"workspace_id": None}, "explicit null detaches the workspace")
    update_case({"permission_mode": ""}, "empty permission mode clears the pin")
    update_case({"permission_mode": "deny-all"}, "hyphen spelling normalises")
    update_case({"cron": None}, "null cron is refused")
    update_case({"prompt": None}, "null prompt is refused")
    update_case({"cron": "0 9 * *"}, "invalid cron is refused")
    update_case({"prompt": ""}, "empty prompt is refused")
    update_case({"agent_id": "nope"}, "unknown agent is refused")
    update_case({"enabled": None}, "null enabled is refused")

    # ------------------------------------------------------------- delete + 404
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        state.monitor_store = fresh_store(Path(directory))
        try:
            result = case_delete(BASE)
            leftover = state.monitor_store.list_schedules()
        finally:
            state.monitor_store._conn.close()
    result["rows_left"] = len(leftover)
    add("delete", "delete removes the row and reports once", result, base=BASE)

    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        state.monitor_store = fresh_store(Path(directory))
        try:
            result = outcome(
                lambda: schedule_api.update_schedule(
                    "missing", ScheduleUpdateRequest(enabled=False)
                )
            )
        finally:
            state.monitor_store._conn.close()
    add("update", "unknown id is 404", result, base=BASE, changes={"enabled": False},
        missing_id=True)

    payload = {
        "generated_at": datetime.now(UTC).isoformat(),
        "agents": [agent_id for agent_id, _ in AGENTS],
        "models": [model_id for model_id, _ in MODELS],
        "workspaces": [workspace_id for workspace_id, _, _ in WORKSPACES],
        "default_agent": "build",
        "prompt_limit": 8000,
        "fields": list(FIELDS),
        "cases": cases,
    }
    OUT.write_text(json.dumps(payload, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    return payload


if __name__ == "__main__":
    payload = run()
    accepted = sum(1 for case in payload["cases"] if case["expected"].get("ok"))
    rejected = sum(
        1 for case in payload["cases"] if case["expected"].get("ok") is False
    )
    print(f"wrote {OUT}")
    print(f"{len(payload['cases'])} cases: {accepted} accepted, {rejected} rejected")
