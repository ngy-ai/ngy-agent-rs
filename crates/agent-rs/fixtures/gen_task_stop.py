"""Capture what `POST /api/tasks/{id}/stop` answers and leaves behind.

`routes/task_api.py::stop_task` is the authority for the click that settles a
task record: an unknown task is a 404, a settled task is left alone with
`stopped: false`, and a live one is signalled, settled to `stopped` on the
spot, and published. A worker that answers later cannot flip the status back
(`_SqliteTaskStore.finish_task`), which is why the same click can be followed
by a late `finish_task` without changing the record.

Each case builds a fresh database with the real schema and drives the real
FastAPI route through `TestClient`; the task stop registry is the real
`commons.state` one. The production database is never written: the store is
swapped to the temporary file before any request and the row counts are
compared before and after.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/crates/agent-rs/fixtures/gen_task_stop.py
"""

from __future__ import annotations

import json
import sqlite3
import sys
import tempfile
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi.testclient import TestClient  # noqa: E402

import main as app_main  # noqa: E402
from commons import state  # noqa: E402
from dao import _SqliteTaskStore  # noqa: E402
from dao.sessions import SessionCreate  # noqa: E402
from dao.tasks import TaskCreate, TaskFinish, TaskUpdate  # noqa: E402

OUT = Path(__file__).with_name("task_stop.json")
PRODUCTION = ROOT / "monitor_tasks.db"

# The cases mirror `test/task_stop_test.py`: the running/waiting click, the
# second click, the settled task, the late worker (both after a stop and after
# a revert) and the unknown id.
CASES = [
    {
        "name": "running_is_settled",
        "initial": "running",
        "register": True,
        "steps": [{"op": "stop"}],
    },
    {
        "name": "waiting_is_settled",
        "initial": "waiting",
        "register": True,
        "steps": [{"op": "stop"}],
    },
    {
        "name": "second_click_does_nothing",
        "initial": "running",
        "register": True,
        "steps": [{"op": "stop"}, {"op": "stop"}],
    },
    {
        "name": "finished_task_is_untouched",
        "initial": "running",
        "register": False,
        "steps": [
            {"op": "finish", "success": True, "result": "all done", "status": None},
            {"op": "stop"},
        ],
    },
    {
        "name": "late_worker_cannot_undo_stop",
        "initial": "running",
        "register": True,
        "steps": [
            {"op": "stop"},
            {"op": "finish", "success": True, "result": "answered anyway", "status": None},
        ],
    },
    {
        "name": "revert_is_not_undone_by_late_worker",
        "initial": "running",
        "register": True,
        "steps": [
            {"op": "stop"},
            {"op": "set_status", "status": "reverted"},
            {"op": "finish", "success": False, "result": None, "status": "stopped"},
        ],
    },
    {
        "name": "unknown_task_is_404",
        "initial": None,
        "register": False,
        "steps": [{"op": "stop", "target": "missing"}],
    },
]


def row_counts(path: Path) -> tuple[int, ...]:
    if not path.exists():
        return ()
    connection = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    try:
        return tuple(
            connection.execute(f'SELECT COUNT(*) FROM "{table}"').fetchone()[0]
            for table in ("tasks", "events", "sessions", "memories")
        )
    finally:
        connection.close()


def create_task(store: _SqliteTaskStore, session_id: str, status: str) -> str:
    task_id = store.create_task(
        TaskCreate(query="do something", provider="do something", session_id=session_id)
    ).task_id
    if status != "running":
        store.update_task(task_id, TaskUpdate(status=status))
    return task_id


def run_case(
    client: TestClient, store: _SqliteTaskStore, session_id: str, case: dict
) -> dict:
    initial = case["initial"]
    task_id = create_task(store, session_id, initial) if initial is not None else None
    event = state.register_task_stop(task_id) if case["register"] else None
    responses = []
    for step in case["steps"]:
        op = step["op"]
        if op == "stop":
            target = "missing" if step.get("target") == "missing" else task_id
            response = client.post(f"/api/tasks/{target}/stop")
            body = response.json()
            entry = {"status_code": response.status_code}
            if "stopped" in body:
                entry["stopped"] = body["stopped"]
            if "detail" in body:
                entry["detail"] = body["detail"]
            responses.append(entry)
        elif op == "finish":
            store.finish_task(
                task_id,
                TaskFinish(
                    success=bool(step.get("success")),
                    result=step.get("result"),
                    status=step.get("status"),
                ),
            )
        elif op == "set_status":
            store.update_task(task_id, TaskUpdate(status=step["status"]))
        else:
            raise SystemExit(f"unknown step {op!r}")
    final = None
    if task_id is not None:
        row = next(
            item
            for item in store.list_tasks(session_id=session_id)
            if item["task_id"] == task_id
        )
        final = {"status": str(row["status"]), "result": str(row["result"] or "")}
    return {
        "name": case["name"],
        "initial": initial,
        "register": bool(case["register"]),
        "steps": case["steps"],
        "responses": responses,
        "flag_set": bool(event.is_set()) if event is not None else None,
        "final": final,
    }


def main() -> int:
    before = row_counts(PRODUCTION)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        store = _SqliteTaskStore(Path(tmp) / "monitor_tasks.db")
        previous = state.monitor_store
        state.monitor_store = store
        try:
            client = TestClient(app_main.app)
            session_id = store.create_session(SessionCreate(name="conversation")).session_id
            cases = []
            for case in CASES:
                state._task_stop_events.clear_all()
                cases.append(run_case(client, store, session_id, case))
        finally:
            state._task_stop_events.clear_all()
            state.monitor_store = previous
            store.close()
    after = row_counts(PRODUCTION)
    if before != after:
        raise SystemExit("the production database changed while generating the fixture")
    snapshot = {
        "_source": "routes/task_api.py::stop_task via FastAPI TestClient; "
        "commons/state.py task-stop registry; dao/tasks.py finish_task",
        "cases": cases,
    }
    OUT.write_text(json.dumps(snapshot, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {OUT} ({len(cases)} cases)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
