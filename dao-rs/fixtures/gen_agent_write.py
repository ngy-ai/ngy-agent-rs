"""Dump what the agent **write** routes accept and reject.

The read half (`gen_overview.py`) pins the rows the list returns. This half is
about what `POST` / `PUT` / `DELETE /api/agents` decide: the id and the two
stamps the store invents, the three JSON columns written as text (they are
compared byte for byte, so `", "` between list items and `\\uXXXX` for anything
outside ASCII matter), and the two kinds of refusal — a 422 from the schema and a
404 / 400 from the route.

Two things here are surprising enough that they are the reason this fixture
exists rather than a handful of unit tests:

* **`exclude_unset` reaches nested models.** `PUT` with
  `mcp_servers: [{"name": "y", "target": "cmd"}]` stores exactly that — no
  `transport`, no `mcp_id`. The create route stores all four keys with their
  defaults. Same column, two shapes, decided by which route wrote it.
* **an explicit `null` on `skill_names` or `mcp_servers` is a 500.** The schema
  allows `null`, `exclude_unset` keeps it, and `json.dumps(list(None))` raises
  `TypeError`, which nothing catches. `tool_names: null` is fine — it means "all
  tools".

Each case runs the real route through `TestClient` against a fresh temporary
database, with `raise_server_exceptions=False` so the 500 is recorded instead of
killing the run. Timestamps are replaced by markers (`<stamp>`) and the created
id by `<generated>`: both are clock/random, and "kept `created_at`" / "moved
`updated_at`" are the facts the port has to reproduce.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_agent_write.py
"""

from __future__ import annotations

import json
import sys
import tempfile
import uuid
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi.testclient import TestClient  # noqa: E402

import main  # noqa: E402
from commons import state  # noqa: E402
from commons.schemas.agents import AgentItemResponse  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("agent_write.json")

# `AgentItemResponse`'s fields, in the order it declares them.
FIELDS = list(AgentItemResponse.model_fields)

# The three columns that hold JSON text — the part a byte comparison is about.
JSON_COLUMNS = ("tool_names", "skill_names", "mcp_servers")

# Every case starts from this agent, created through the same route the page uses.
BASE = {
    "name": "Seed",
    "icon": "wrench",
    "description": "基础描述",
    "system_prompt": "你是种子智能体。",
    "tool_names": ["read_file", "grep"],
    "skill_names": ["cite_sources"],
    "mcp_servers": [
        {"name": "seed-mcp", "transport": "stdio", "target": "cmd /c echo hi", "mcp_id": "m-seed"}
    ],
}

cases: list[dict] = []


def stored_row(store: _SqliteTaskStore, agent_id: str | None) -> dict | None:
    """The agent's row as SQLite holds it, or `None` when it is gone."""
    if agent_id is None:
        return None
    row = store._conn.execute(
        "SELECT agent_id, name, icon, description, system_prompt, tool_names,"
        " skill_names, mcp_servers, is_builtin FROM agents WHERE agent_id = ?",
        (agent_id,),
    ).fetchone()
    if row is None:
        return None
    return {
        "agent_id": row["agent_id"],
        "name": row["name"],
        "icon": row["icon"],
        "description": row["description"],
        "system_prompt": row["system_prompt"],
        # `None` stays `None` — NULL is "every registered tool", not "no tools".
        "tool_names": row["tool_names"],
        "skill_names": row["skill_names"],
        "mcp_servers": row["mcp_servers"],
        "is_builtin": bool(row["is_builtin"]),
    }


def stamps(store: _SqliteTaskStore, agent_id: str | None) -> tuple[str, str] | None:
    if agent_id is None:
        return None
    row = store._conn.execute(
        "SELECT created_at, updated_at FROM agents WHERE agent_id = ?", (agent_id,)
    ).fetchone()
    if row is None:
        return None
    return row["created_at"], row["updated_at"]


def masked(value: dict) -> dict:
    """The response body without the clock."""
    masked = dict(value)
    for key in ("created_at", "updated_at"):
        if key in masked:
            masked[key] = "<stamp>"
    return masked


def already_id(value: dict) -> str | None:
    """The id a body names, when it names one (the delete route answers with it)."""
    found = value.get("agent_id")
    return found if isinstance(found, str) else None


def run_case(op: str, label: str, payload: dict, target: str = "seed") -> None:
    """Run one case in its own database and append what it decided."""
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        store = _SqliteTaskStore(Path(directory) / "monitor_tasks.db")
        state.monitor_store = store
        client = TestClient(main.app, raise_server_exceptions=False)
        try:
            seed_id = client.post("/api/agents", json=BASE).json()["agent_id"]

            # Which row the case is about. `missing` is a random id, so nothing in
            # the database can match it.
            if target == "seed":
                agent_id: str | None = seed_id
            elif target == "builtin":
                agent_id = "ask"
            elif target == "missing":
                agent_id = str(uuid.uuid4())
            else:  # a create names no row up front
                agent_id = None

            before = stamps(store, agent_id)
            expected: dict = {}

            if op == "create":
                response = client.post("/api/agents", json=payload)
            elif op == "update":
                response = client.put(f"/api/agents/{agent_id}", json=payload)
            elif op == "delete":
                response = client.delete(f"/api/agents/{agent_id}")
            else:  # pragma: no cover - the fixture is written by hand
                raise SystemExit(f"unknown op {op}")

            expected["status"] = response.status_code
            if response.status_code == 200:
                body = response.json()
                if op == "create":
                    # `uuid4()` differs on every run; the shape is what matters.
                    agent_id = already_id(body)
                    expected["agent_id_generated"] = True
                    body["agent_id"] = "<generated>"
                expected["value"] = masked(body)
            else:
                detail = (
                    response.json().get("detail", [])
                    if response.status_code == 422
                    else []
                )
                if detail:
                    expected["fields"] = sorted(
                        {str(item["loc"][-1]) for item in detail if "loc" in item}
                    )
                if response.status_code in (400, 404):
                    # The route's own sentence, in English — the same words the
                    # window shows, because there is a source sentence to keep.
                    expected["detail"] = response.json().get("detail")
                if response.status_code >= 500:
                    expected["crash"] = response.text.strip()

            expected["stored"] = stored_row(store, agent_id)
            # The created id is `uuid4()`; the seeded one belongs to this run. Both
            # are replaced so the fixture says "the row it just made" / "the row the
            # case was about" instead of an id only this run knows.
            if expected["stored"] is not None:
                expected["stored"]["agent_id"] = (
                    "<generated>" if expected.get("agent_id_generated") else "<target>"
                )
            if not expected.get("agent_id_generated") and isinstance(
                expected.get("value"), dict
            ):
                expected["value"]["agent_id"] = "<target>"
            if before is not None:
                after = stamps(store, agent_id)
                if after is not None:
                    expected["created_at_kept"] = after[0] == before[0]
                    expected["updated_at_changed"] = after[1] != before[1]

            if op == "delete" and response.status_code == 200:
                # The route answers `{agent_id, deleted}`. The second call is the
                # interesting one: the row is gone.
                second = client.delete(f"/api/agents/{agent_id}")
                expected["second_status"] = second.status_code
                expected["second_body"] = (
                    second.json()
                    if second.headers.get("content-type", "").startswith("application/json")
                    else second.text
                )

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
    run_case("create", "name only", {"name": "A"}, target="create")
    run_case(
        "create",
        "every field",
        {
            "name": "完整智能体",
            "icon": "message",
            "description": '描述里有引号"和反斜杠\\',
            "system_prompt": "第一行\n第二行\t制表",
            "tool_names": ["read_file", "write_file"],
            "skill_names": ["step_by_step", "self_reflect"],
            "mcp_servers": [
                {"name": "srv", "transport": "http", "target": "https://例子.cn/mcp", "mcp_id": "m1"}
            ],
        },
        target="create",
    )
    run_case("create", "one tool", {"name": "T", "tool_names": ["read_file"]}, target="create")
    run_case("create", "no tools at all", {"name": "T", "tool_names": []}, target="create")
    run_case("create", "tools null means all tools", {"name": "T", "tool_names": None}, target="create")
    run_case(
        "create",
        "mcp entry keeps only the four known keys",
        {
            "name": "M",
            "mcp_servers": [
                {"name": "srv", "transport": "sse", "target": "u", "mcp_id": "m2", "extra": 1}
            ],
        },
        target="create",
    )
    run_case(
        "create",
        "mcp entry fills the defaults",
        {"name": "M", "mcp_servers": [{"name": "bare"}]},
        target="create",
    )
    run_case(
        "create",
        "mcp entry with an explicit null id",
        {"name": "M", "mcp_servers": [{"name": "bare", "mcp_id": None}]},
        target="create",
    )
    run_case("create", "empty name", {"name": ""}, target="create")
    run_case("create", "missing name", {"icon": "wrench"}, target="create")
    run_case("create", "name at the 120 ceiling", {"name": "名" * 120}, target="create")
    run_case("create", "name one past the ceiling", {"name": "名" * 121}, target="create")
    run_case("create", "icon with a capital", {"name": "A", "icon": "Wrench"}, target="create")
    run_case("create", "icon with a dot", {"name": "A", "icon": "a.b"}, target="create")
    # Python's `$` matches before one trailing newline, so this passes the schema.
    run_case("create", "icon with a trailing newline", {"name": "A", "icon": "a\n"}, target="create")
    run_case("create", "icon at the 32 ceiling", {"name": "A", "icon": "a" * 32}, target="create")
    run_case("create", "icon one past the ceiling", {"name": "A", "icon": "a" * 33}, target="create")
    run_case(
        "create", "description at the 2000 ceiling", {"name": "A", "description": "字" * 2000},
        target="create",
    )
    run_case(
        "create", "description one past the ceiling", {"name": "A", "description": "字" * 2001},
        target="create",
    )
    run_case("create", "skill names null", {"name": "A", "skill_names": None}, target="create")
    run_case("create", "mcp servers null", {"name": "A", "mcp_servers": None}, target="create")
    run_case(
        "create", "mcp entry with no name", {"name": "A", "mcp_servers": [{"target": "x"}]},
        target="create",
    )
    run_case(
        "create",
        "mcp transport past the ceiling",
        {"name": "A", "mcp_servers": [{"name": "s", "transport": "t" * 33}]},
        target="create",
    )
    run_case(
        "create",
        "mcp target past the ceiling",
        {"name": "A", "mcp_servers": [{"name": "s", "target": "u" * 1025}]},
        target="create",
    )
    run_case(
        "create",
        "mcp id past the ceiling",
        {"name": "A", "mcp_servers": [{"name": "s", "mcp_id": "i" * 65}]},
        target="create",
    )

    # -- update ------------------------------------------------------------
    run_case("update", "empty body changes nothing", {})
    run_case("update", "name only", {"name": "改过的名字"})
    run_case("update", "text fields explicitly null", {"name": None, "description": None})
    run_case("update", "system prompt with newlines", {"system_prompt": "一行\n两行\n"})
    run_case("update", "icon cleared", {"icon": ""})
    run_case("update", "tools null becomes all tools", {"tool_names": None})
    run_case("update", "tools emptied", {"tool_names": []})
    run_case("update", "tools replaced", {"tool_names": ["glob", "read_file"]})
    run_case("update", "skills emptied", {"skill_names": []})
    run_case("update", "skills null crashes", {"skill_names": None})
    run_case("update", "mcp emptied", {"mcp_servers": []})
    run_case(
        "update",
        "mcp replaced keeps only the keys the body carried",
        {"mcp_servers": [{"name": "y", "target": "cmd"}]},
    )
    run_case("update", "mcp null crashes", {"mcp_servers": None})
    run_case("update", "unknown id", {"name": "x"}, target="missing")
    run_case("update", "name emptied", {"name": ""})
    run_case("update", "icon with a space", {"icon": "a b"})
    run_case("update", "description one past the ceiling", {"description": "字" * 2001})

    # -- delete ------------------------------------------------------------
    run_case("delete", "the seeded agent", {}, target="seed")
    run_case("delete", "a built-in agent", {}, target="builtin")
    run_case("delete", "an unknown id", {}, target="missing")

    OUT.write_text(
        json.dumps(
            {"fields": FIELDS, "json_columns": list(JSON_COLUMNS), "cases": cases},
            ensure_ascii=False,
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    print(f"wrote {OUT} with {len(cases)} cases")


if __name__ == "__main__":
    generate()
