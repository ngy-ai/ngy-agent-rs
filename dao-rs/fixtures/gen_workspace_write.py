"""Dump what the workspace **write** routes accept, reject and cascade.

The read half (`gen_overview.py`) pins the rows the list returns. This half is
about `POST` / `PUT` / `DELETE /api/workspaces`, and it exists because three of
the decisions there are not obvious from the schema:

* **the length check runs before the strip.** `"  "` is a three-character name,
  so the schema accepts it and the route stores `""`. A window that trims first
  would answer 422 where the source answers 200 with an empty name.
* **a delete is three statements, and the commit happens before the 404.** The
  sessions are unbound and the project's ``workspace:<id>`` task board is dropped
  even when the workspace row itself is missing — the route only asks for the
  affected-row count afterwards.
* **`null` is not `""` on update.** `null` keeps the stored value; an empty body
  changes nothing; an empty string is stripped into the column.

Each case runs through `TestClient` against a fresh temporary database, with
`raise_server_exceptions=False`. The clock columns are replaced by markers and
the generated id by `<generated>`.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_workspace_write.py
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
from commons.schemas.workspace import WorkspaceItemResponse  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("workspace_write.json")

FIELDS = list(WorkspaceItemResponse.model_fields)

BASE = {"name": "Seed", "root_path": "E:/seed"}

cases: list[dict] = []


def seed(store: _SqliteTaskStore, client: TestClient) -> str:
    """The workspace every case starts from, plus one session and one board task
    that point at it — the rows a delete has to unbind and drop."""
    workspace_id = client.post("/api/workspaces", json=BASE).json()["workspace_id"]
    now = datetime.now(UTC).isoformat()
    store._conn.execute(
        "INSERT INTO sessions (session_id, name, workspace_id, created_at, updated_at)"
        " VALUES ('s-seed', 'Seed session', ?, ?, ?)",
        (workspace_id, now, now),
    )
    for board_id, task_id in (
        (f"workspace:{workspace_id}", "t1"),
        (f"workspace:{workspace_id}", "t2"),
        ("session:elsewhere", "t1"),
    ):
        store._conn.execute(
            "INSERT INTO board_tasks (board_id, task_id, subject, status, created_at, updated_at)"
            " VALUES (?, ?, 'subj', 'todo', ?, ?)",
            (board_id, task_id, now, now),
        )
    store._conn.commit()
    return workspace_id


def stored_row(store: _SqliteTaskStore, workspace_id: str | None) -> dict | None:
    if workspace_id is None:
        return None
    row = store._conn.execute(
        "SELECT workspace_id, name, root_path FROM workspaces WHERE workspace_id = ?",
        (workspace_id,),
    ).fetchone()
    if row is None:
        return None
    return {
        "workspace_id": row["workspace_id"],
        "name": row["name"],
        "root_path": row["root_path"],
    }


def stamps(store: _SqliteTaskStore, workspace_id: str | None) -> tuple[str, str] | None:
    if workspace_id is None:
        return None
    row = store._conn.execute(
        "SELECT created_at, updated_at FROM workspaces WHERE workspace_id = ?",
        (workspace_id,),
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


def run_case(op: str, label: str, payload: dict, target: str = "seed") -> None:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        store = _SqliteTaskStore(Path(directory) / "monitor_tasks.db")
        state.monitor_store = store
        client = TestClient(main.app, raise_server_exceptions=False)
        try:
            seed_id = seed(store, client)
            if target == "seed":
                workspace_id: str | None = seed_id
            elif target == "missing":
                workspace_id = str(uuid.uuid4())
            else:  # a create names no row up front
                workspace_id = None

            before = stamps(store, workspace_id)
            expected: dict = {}

            if op == "create":
                response = client.post("/api/workspaces", json=payload)
            elif op == "update":
                response = client.put(f"/api/workspaces/{workspace_id}", json=payload)
            elif op == "delete":
                response = client.delete(f"/api/workspaces/{workspace_id}")
            else:  # pragma: no cover - the fixture is written by hand
                raise SystemExit(f"unknown op {op}")

            expected["status"] = response.status_code
            if response.status_code == 200:
                body = response.json()
                if op == "create":
                    workspace_id = body["workspace_id"]
                    expected["workspace_id_generated"] = True
                    body["workspace_id"] = "<generated>"
                expected["value"] = masked(body)
            else:
                detail = response.json().get("detail", []) if response.status_code == 422 else []
                if detail:
                    expected["fields"] = sorted(
                        {str(item["loc"][-1]) for item in detail if "loc" in item}
                    )
                if response.status_code in (400, 404):
                    expected["detail"] = response.json().get("detail")

            expected["stored"] = stored_row(store, workspace_id)
            if expected["stored"] is not None:
                expected["stored"]["workspace_id"] = (
                    "<generated>" if expected.get("workspace_id_generated") else "<target>"
                )
            if not expected.get("workspace_id_generated") and isinstance(
                expected.get("value"), dict
            ):
                expected["value"]["workspace_id"] = "<target>"
            if before is not None:
                after = stamps(store, workspace_id)
                if after is not None:
                    expected["created_at_kept"] = after[0] == before[0]
                    expected["updated_at_changed"] = after[1] != before[1]

            if op == "delete":
                # The two cascades: the session lost its binding, and only the
                # deleted workspace's board went — `session:elsewhere` is a control.
                row = store._conn.execute(
                    "SELECT workspace_id FROM sessions WHERE session_id = 's-seed'"
                ).fetchone()
                session_workspace = row["workspace_id"] if row is not None else "<no-session>"
                # The seed id is `uuid4()`, so "still bound to the row this case was
                # about" is the fact, not the literal.
                if session_workspace == seed_id:
                    session_workspace = "<target>"
                expected["session_workspace_id"] = session_workspace
                expected["board_rows"] = store._conn.execute(
                    "SELECT COUNT(*) FROM board_tasks"
                ).fetchone()[0]
                expected["other_board_rows"] = store._conn.execute(
                    "SELECT COUNT(*) FROM board_tasks WHERE board_id = 'session:elsewhere'"
                ).fetchone()[0]
                if response.status_code == 200:
                    second = client.delete(f"/api/workspaces/{workspace_id}")
                    expected["second_status"] = second.status_code

            cases.append(
                {
                    "op": op,
                    "label": label,
                    "payload": payload,
                    "target": target,
                    "expected": expected,
                }
            )
        finally:
            store._conn.close()


def generate() -> None:
    # -- create ------------------------------------------------------------
    # The seed row already owns `E:/seed`; the Rust port requires unique roots
    # (ADR-176), so this case creates under a second root to stay about the
    # route's create shape rather than the new uniqueness rule.
    run_case(
        "create", "name and root", {"name": "Seed", "root_path": "E:/seed2"},
        target="create",
    )
    run_case(
        "create", "both fields are stripped", {"name": "  A  ", "root_path": "  E:/a  "},
        target="create",
    )
    # The schema counts the raw text, so whitespace clears `min_length`.
    run_case("create", "whitespace name stores empty", {"name": "  ", "root_path": "E:/a"},
             target="create")
    run_case("create", "whitespace root stores empty", {"name": "A", "root_path": "  "},
             target="create")
    run_case("create", "empty name", {"name": "", "root_path": "E:/a"}, target="create")
    run_case("create", "missing root", {"name": "A"}, target="create")
    run_case("create", "null name", {"name": None, "root_path": "E:/a"}, target="create")
    run_case("create", "name at the 120 ceiling", {"name": "名" * 120, "root_path": "E:/a"},
             target="create")
    run_case("create", "name one past the ceiling", {"name": "名" * 121, "root_path": "E:/a"},
             target="create")
    run_case(
        "create", "root at the 1024 ceiling", {"name": "A", "root_path": "E:/" + "p" * 1021},
        target="create",
    )
    run_case(
        "create", "root one past the ceiling", {"name": "A", "root_path": "E:/" + "p" * 1022},
        target="create",
    )

    # -- update ------------------------------------------------------------
    run_case("update", "empty body changes nothing", {})
    run_case("update", "name only", {"name": "改过的名字"})
    run_case("update", "root only", {"root_path": "D:/moved"})
    run_case("update", "both trimmed", {"name": "  B  ", "root_path": "  E:/b  "})
    run_case("update", "null keeps both", {"name": None, "root_path": None})
    run_case("update", "name emptied", {"name": ""})
    run_case("update", "whitespace name stores empty", {"name": "  "})
    run_case("update", "unknown id", {"name": "x"}, target="missing")
    run_case("update", "name one past the ceiling", {"name": "名" * 121})
    run_case("update", "root one past the ceiling", {"root_path": "E:/" + "p" * 1022})

    # -- delete ------------------------------------------------------------
    run_case("delete", "the seeded workspace", {}, target="seed")
    run_case("delete", "an unknown id", {}, target="missing")

    OUT.write_text(
        json.dumps({"fields": FIELDS, "cases": cases}, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )
    print(f"wrote {OUT} with {len(cases)} cases")


if __name__ == "__main__":
    generate()
