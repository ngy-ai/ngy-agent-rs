"""Dump what the session rename / delete routes accept, reject and cascade.

This complements `console_fixture` (which tests `create_session` and `delete_task`
directly against the Rust SQL). The source route has two quirks worth pinning:

* **the length check runs before the strip.** ``"  "`` is a two-character name, so
  the schema accepts it and the route stores ``""``.
* **the last session cannot be deleted.** ``DELETE /api/sessions/{id}`` answers
  400 before looking at the id when only one session row exists, and a delete
  removes the session's events, tasks and session_todos in one commit.

Each case runs through `TestClient` against a fresh temporary database, with
`raise_server_exceptions=False`. Clock columns are replaced by markers.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_session_write.py
"""

from __future__ import annotations

import json
import sys
import tempfile
import uuid
from datetime import UTC, datetime
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi.testclient import TestClient  # noqa: E402

import main  # noqa: E402
from commons import state  # noqa: E402
from commons.schemas.sessions import SessionItemResponse  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402


OUT = Path(__file__).with_name("session_write.json")

FIELDS = list(SessionItemResponse.model_fields)

cases: list[dict] = []


def seed(store: _SqliteTaskStore, client: TestClient, single: bool = False) -> str:
    """Seed the session under test plus a second row, its task, event and todos."""
    now = datetime.now(UTC).isoformat()
    store._conn.execute(
        "INSERT INTO sessions (session_id, name, workspace_id, created_at, updated_at)"
        " VALUES ('s-seed', 'Seed session', NULL, ?, ?)",
        (now, now),
    )
    store._conn.execute(
        "INSERT INTO sessions (session_id, name, workspace_id, created_at, updated_at)"
        " VALUES ('s-other', 'Other session', NULL, ?, ?)",
        (now, now),
    )
    store._conn.execute(
        "INSERT INTO tasks (task_id, query, provider, status, created_at, updated_at, session_id)"
        " VALUES ('t-seed', 'turn seed', 'openai', 'success', ?, ?, 's-seed')",
        (now, now),
    )
    store._conn.execute(
        "INSERT INTO tasks (task_id, query, provider, status, created_at, updated_at, session_id)"
        " VALUES ('t-other', 'turn other', 'openai', 'success', ?, ?, 's-other')",
        (now, now),
    )
    store._conn.execute(
        "INSERT INTO events (event_id, task_id, timestamp, category, title, source, data)"
        " VALUES ('e-seed', 't-seed', ?, 'user_message', 'title', 'web', '{}')",
        (now,),
    )
    store._conn.execute(
        "INSERT INTO events (event_id, task_id, timestamp, category, title, source, data)"
        " VALUES ('e-other', 't-other', ?, 'user_message', 'title', 'web', '{}')",
        (now,),
    )
    store._conn.execute(
        "INSERT INTO session_todos (session_id, items, task_id, updated_at)"
        " VALUES ('s-seed', '[]', 't-seed', ?)",
        (now,),
    )
    store._conn.execute(
        "INSERT INTO session_todos (session_id, items, task_id, updated_at)"
        " VALUES ('s-other', '[]', 't-other', ?)",
        (now,),
    )
    if single:
        # Leave exactly one session row: the store bootstraps a default session,
        # so deleting only `s-other` is not enough for the "last session" guard.
        store._conn.execute(
            "DELETE FROM events WHERE task_id IN"
            " (SELECT task_id FROM tasks WHERE session_id != 's-seed')"
        )
        store._conn.execute("DELETE FROM tasks WHERE session_id != 's-seed'")
        store._conn.execute("DELETE FROM session_todos WHERE session_id != 's-seed'")
        store._conn.execute("DELETE FROM sessions WHERE session_id != 's-seed'")
    store._conn.commit()
    return "s-seed"


def stored_session(store: _SqliteTaskStore, session_id: str | None) -> dict | None:
    if session_id is None:
        return None
    row = store._conn.execute(
        "SELECT session_id, name, workspace_id, created_at, updated_at"
        " FROM sessions WHERE session_id = ?",
        (session_id,),
    ).fetchone()
    if row is None:
        return None
    return {
        "session_id": row["session_id"],
        "name": row["name"],
        "workspace_id": row["workspace_id"],
        "created_at": row["created_at"],
        "updated_at": row["updated_at"],
    }


def stamps(store: _SqliteTaskStore, session_id: str | None) -> tuple[str, str] | None:
    if session_id is None:
        return None
    row = store._conn.execute(
        "SELECT created_at, updated_at FROM sessions WHERE session_id = ?",
        (session_id,),
    ).fetchone()
    if row is None:
        return None
    return row["created_at"], row["updated_at"]


def masked(value: dict) -> dict:
    masked_value = dict(value)
    for key in ("created_at", "updated_at"):
        if key in masked_value:
            masked_value[key] = "<stamp>"
    return masked_value


def counts(store: _SqliteTaskStore, session_id: str) -> dict[str, int]:
    return {
        "sessions": store._conn.execute("SELECT COUNT(*) FROM sessions").fetchone()[0],
        "tasks_of_session": store._conn.execute(
            "SELECT COUNT(*) FROM tasks WHERE session_id = ?", (session_id,)
        ).fetchone()[0],
        "other_tasks": store._conn.execute(
            "SELECT COUNT(*) FROM tasks WHERE session_id != ?", (session_id,)
        ).fetchone()[0],
        "events_of_session": store._conn.execute(
            "SELECT COUNT(*) FROM events WHERE task_id IN"
            " (SELECT task_id FROM tasks WHERE session_id = ?)",
            (session_id,),
        ).fetchone()[0],
        "todos_of_session": store._conn.execute(
            "SELECT COUNT(*) FROM session_todos WHERE session_id = ?", (session_id,)
        ).fetchone()[0],
    }


def run_case(op: str, label: str, payload: dict | None, target: str = "seed",
             single: bool = False) -> None:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        store = _SqliteTaskStore(Path(directory) / "monitor_tasks.db")
        state.monitor_store = store
        client = TestClient(main.app, raise_server_exceptions=False)
        try:
            seed(store, client, single=single)
            if target == "seed":
                session_id: str | None = "s-seed"
            elif target == "missing":
                session_id = str(uuid.uuid4())
            else:
                session_id = "s-other"
            before = stamps(store, session_id)
            before_counts = counts(store, session_id)
            expected: dict = {}

            if op == "rename":
                response = client.put(f"/api/sessions/{session_id}", json=payload)
            elif op == "delete":
                response = client.delete(f"/api/sessions/{session_id}")
            else:  # pragma: no cover - the fixture is written by hand
                raise SystemExit(f"unknown op {op}")

            expected["status"] = response.status_code
            if response.status_code == 200:
                body = response.json()
                expected["value"] = masked(body)
            else:
                detail = response.json().get("detail", []) if response.status_code == 422 else []
                if detail:
                    expected["fields"] = sorted(
                        {str(item["loc"][-1]) for item in detail if "loc" in item}
                    )
                if response.status_code in (400, 404):
                    expected["detail"] = response.json().get("detail")

            stored = stored_session(store, session_id)
            if stored is not None:
                stored = masked(stored)
            expected["stored"] = stored
            if isinstance(expected.get("value"), dict) and "session_id" in expected["value"]:
                expected["value"]["session_id"] = session_id
            if before is not None:
                after = stamps(store, session_id)
                if after is not None:
                    expected["created_at_kept"] = after[0] == before[0]
                    expected["updated_at_changed"] = after[1] != before[1]

            expected["before_counts"] = before_counts
            expected["after_counts"] = counts(store, session_id)

            cases.append(
                {
                    "op": op,
                    "label": label,
                    "payload": payload,
                    "target": target,
                    "single": single,
                    "expected": expected,
                }
            )
        finally:
            store._conn.close()


def generate() -> None:
    # -- rename ------------------------------------------------------------
    run_case("rename", "plain name", {"name": "Renamed"})
    run_case("rename", "name is stripped", {"name": "  Renamed  "})
    run_case("rename", "whitespace name stores empty", {"name": "  "})
    run_case("rename", "empty name", {"name": ""})
    run_case("rename", "missing name", {})
    run_case("rename", "name at the 120 ceiling", {"name": "x" * 120})
    run_case("rename", "name one past the ceiling", {"name": "x" * 121})
    run_case("rename", "unknown id", {"name": "x"}, target="missing")
    run_case("rename", "unknown id with over-long name", {"name": "x" * 121}, target="missing")

    # -- delete ------------------------------------------------------------
    run_case("delete", "the seeded session with rows", {}, target="seed")
    run_case("delete", "another session with rows", {}, target="other")
    run_case("delete", "an unknown id", {}, target="missing")
    run_case("delete", "the last remaining session", {}, target="seed", single=True)
    run_case("delete", "unknown id when only one session exists", {}, target="missing",
             single=True)

    OUT.write_text(
        json.dumps({"fields": FIELDS, "cases": cases}, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )
    print(f"wrote {OUT} with {len(cases)} cases")


if __name__ == "__main__":
    generate()
