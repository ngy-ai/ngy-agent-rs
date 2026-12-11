"""Dump what the MCP marketplace **write** routes accept, reject and store.

`gen_overview.py` pins what `/api/mcp-servers` lists. This half is
`POST` / `PUT` / `DELETE` on the same resource, and there are three rules worth a
fixture rather than a unit test each:

* **The transport must be one the runtime can open** (`stdio`, `sse`, `http`).
  The check is `is not None and not in MCP_TRANSPORTS`, so a missing or `null`
  transport passes as "unchanged" while an **empty string is a 400** — `""` is a
  named transport that nobody supports.
* **Create and update disagree about an empty name.** `McpServerUpsertRequest.name`
  has `min_length=1`; `McpServerUpdateRequest.name` has only `max_length`, so
  clearing the name on update is accepted. The fixture records both.
* **The transport check runs before the lookup**, so an unknown id with a bogus
  transport is a 400 rather than a 404.

The marketplace store is a module-level singleton in the source (`dao.mcp.mcp_store`)
pointed at the real database; each case builds one on a temporary file and rebinds
the route module's name to it, so nothing here can touch the operator's data.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_mcp_write.py
"""

from __future__ import annotations

import json
import sys
import tempfile
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi.testclient import TestClient  # noqa: E402

import main  # noqa: E402
import routes.mcp_api as mcp_api  # noqa: E402
from dao.mcp import MCP_TRANSPORTS, _SqliteMcpServerStore  # noqa: E402
from routes.mcp_api import McpServerItemResponse  # noqa: E402

OUT = Path(__file__).with_name("mcp_write.json")

FIELDS = list(McpServerItemResponse.model_fields)

SEED = [
    {
        "name": "Seed",
        "description": "本地工具",
        "transport": "stdio",
        "target": "cmd /c echo hi",
    },
    {
        "name": "Remote",
        "description": "",
        "transport": "sse",
        "target": "https://example.cn/sse",
    },
]

cases: list[dict] = []


def stored_row(store: _SqliteMcpServerStore, mcp_id: str | None, generated: bool):
    if mcp_id is None:
        return None
    row = store._conn.execute(
        "SELECT mcp_id, name, description, transport, target, created_at, updated_at"
        " FROM mcp_servers WHERE mcp_id = ?",
        (mcp_id,),
    ).fetchone()
    if row is None:
        return None
    return {
        "mcp_id": "<generated>" if generated else "<target>",
        "name": row["name"],
        "description": row["description"],
        "transport": row["transport"],
        "target": row["target"],
        "created_at": row["created_at"],
        "updated_at": row["updated_at"],
    }


def stamps(store: _SqliteMcpServerStore, mcp_id: str | None):
    if mcp_id is None:
        return None
    row = store._conn.execute(
        "SELECT created_at, updated_at FROM mcp_servers WHERE mcp_id = ?", (mcp_id,)
    ).fetchone()
    if row is None:
        return None
    return row["created_at"], row["updated_at"]


def run_case(op: str, label: str, payload: dict, target: str = "seed") -> None:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        store = _SqliteMcpServerStore(Path(directory) / "monitor_tasks.db")
        mcp_api.mcp_store = store
        client = TestClient(main.app, raise_server_exceptions=False)
        try:
            seed_ids = [client.post("/api/mcp-servers", json=item).json()["mcp_id"] for item in SEED]
            targets = {
                "seed": seed_ids[0],
                "remote": seed_ids[1],
                # A deterministic id nothing in the database can match.
                "missing": "11111111-2222-4333-8444-555555555555",
                "create": None,
            }
            mcp_id = targets[target]
            before = stamps(store, mcp_id)
            expected: dict = {}

            if op == "create":
                response = client.post("/api/mcp-servers", json=payload)
            elif op == "update":
                response = client.put(f"/api/mcp-servers/{mcp_id}", json=payload)
            elif op == "delete":
                response = client.delete(f"/api/mcp-servers/{mcp_id}")
            else:  # pragma: no cover
                raise SystemExit(f"unknown op {op}")

            expected["status"] = response.status_code
            generated = False
            if response.status_code == 200:
                body = response.json()
                if op == "create":
                    generated = True
                    mcp_id = body["mcp_id"]
                body = dict(body)
                for key in ("created_at", "updated_at"):
                    if key in body:
                        body[key] = "<stamp>"
                if "mcp_id" in body:
                    body["mcp_id"] = "<generated>" if generated else "<target>"
                expected["value"] = body
            else:
                if response.status_code == 422:
                    detail = response.json().get("detail", [])
                    if detail:
                        expected["fields"] = sorted(
                            {str(item["loc"][-1]) for item in detail if "loc" in item}
                        )
                if response.status_code in (400, 404):
                    expected["detail"] = response.json().get("detail")

            expected["stored"] = stored_row(store, mcp_id, generated)
            if expected["stored"] is not None:
                expected["stored"]["created_at"] = "<stamp>"
                expected["stored"]["updated_at"] = "<stamp>"

            if before is not None and expected["stored"] is not None:
                after = stamps(store, mcp_id)
                if after is not None:
                    expected["created_at_kept"] = after[0] == before[0]
                    expected["updated_at_changed"] = after[1] != before[1]

            if op == "delete" and response.status_code == 200:
                second = client.delete(f"/api/mcp-servers/{mcp_id}")
                expected["second_status"] = second.status_code
                expected["second_body"] = second.json()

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
    # -- create -----------------------------------------------------------
    run_case("create", "name only", {"name": "A"}, "create")
    run_case(
        "create",
        "every field",
        {
            "name": "完整服务",
            "description": "描述里有引号\"和反斜杠\\",
            "transport": "http",
            "target": "https://例子.cn/mcp",
        },
        "create",
    )
    run_case("create", "transport sse", {"name": "A", "transport": "sse", "target": "u"}, "create")
    run_case("create", "transport stdio", {"name": "A", "transport": "stdio", "target": "cmd"}, "create")
    run_case("create", "transport upper case", {"name": "A", "transport": "STDIO"}, "create")
    run_case("create", "transport empty", {"name": "A", "transport": ""}, "create")
    run_case("create", "transport null", {"name": "A", "transport": None}, "create")
    run_case("create", "empty name", {"name": ""}, "create")
    run_case("create", "missing name", {"transport": "stdio"}, "create")
    run_case("create", "name at the 200 ceiling", {"name": "名" * 200}, "create")
    run_case("create", "name one past the ceiling", {"name": "名" * 201}, "create")
    run_case("create", "description at the 1024 ceiling", {"name": "A", "description": "字" * 1024}, "create")
    run_case("create", "description one past the ceiling", {"name": "A", "description": "字" * 1025}, "create")
    run_case("create", "description null", {"name": "A", "description": None}, "create")
    run_case("create", "target at the 1024 ceiling", {"name": "A", "target": "u" * 1024}, "create")
    run_case("create", "target one past the ceiling", {"name": "A", "target": "u" * 1025}, "create")
    run_case("create", "32 chars but not a known transport", {"name": "A", "transport": "t" * 32}, "create")
    run_case("create", "transport one past the ceiling", {"name": "A", "transport": "t" * 33}, "create")

    # -- update -----------------------------------------------------------
    run_case("update", "empty body changes nothing", {}, "remote")
    run_case("update", "name only", {"name": "改过的名字"}, "remote")
    run_case("update", "name emptied", {"name": ""}, "remote")
    run_case("update", "name explicitly null", {"name": None}, "remote")
    run_case("update", "description null keeps the row", {"description": None}, "remote")
    run_case("update", "description replaced", {"description": "新描述"}, "remote")
    run_case("update", "transport switched to http", {"transport": "http"}, "remote")
    run_case("update", "transport null keeps the row", {"transport": None}, "remote")
    run_case("update", "transport unknown", {"transport": "websocket"}, "remote")
    run_case("update", "target replaced", {"target": "https://example.cn/mcp"}, "remote")
    run_case("update", "unknown id and unknown transport is a 400", {"transport": "ws"}, "missing")
    run_case("update", "unknown id", {"name": "x"}, "missing")

    # -- delete -----------------------------------------------------------
    run_case("delete", "a seeded server", {}, "remote")
    run_case("delete", "an unknown id", {}, "missing")

    OUT.write_text(
        json.dumps(
            {
                "fields": FIELDS,
                "transports": MCP_TRANSPORTS,
                "seed": SEED,
                "cases": cases,
            },
            ensure_ascii=False,
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    print(f"wrote {OUT} with {len(cases)} cases")


if __name__ == "__main__":
    generate()
