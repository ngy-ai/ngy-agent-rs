"""Dump the overview queries from the original store, for the Rust port to match.

The Python store is the reference: this script runs the real `_SqliteTaskStore`
against a temporary database rebuilt from the frozen `overview.sql` snapshot and
writes what its queries returned. The port is then judged by comparing its own
answers to these files, which is a stronger check than recording calls would be
— SQL behaviour is a database state, not a return value, and the state is what
this pins down.

`overview.sql` is generated once from a copy of the production database by
`snapshot_overview_db.py`; the live `monitor_tasks.db` is never read here, so
new sessions or tasks cannot drift these fixtures (ADR-264).

Two things the overview counts are not rows:

* ``tool_names`` comes from ``ToolRegistry`` — a code-level catalog, not the
  database. It is dumped so the Rust mirror of that list cannot drift silently.
* ``/api/healthz`` is a static literal and is not dumped: reading it means booting
  the FastAPI app, which constructs the global store. The port's equivalent is
  "the store opened and answered", which the page load itself proves.

Run from the repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/dump_overview.py
"""

from __future__ import annotations

import importlib
import json
import sqlite3
import sys
import tempfile
from datetime import datetime
from pathlib import Path

# Taken from the working directory, not from this file: the file lives under a
# junction (`<repo>/rust` -> the Rust repo), so resolving it walks out of the
# repository entirely.
ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

import dao.base  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402


def iso(value: datetime | None) -> str | None:
    """Render a stored timestamp the way pydantic serialises it."""
    return value.isoformat() if value is not None else None


def session_row(session) -> dict[str, object]:
    return {
        "session_id": session.session_id,
        "name": session.name,
        "workspace_id": session.workspace_id,
        "created_at": iso(session.created_at),
        "updated_at": iso(session.updated_at),
        "task_count": session.task_count,
    }


def workspace_row(workspace) -> dict[str, object]:
    return {
        "workspace_id": workspace.workspace_id,
        "name": workspace.name,
        "root_path": workspace.root_path,
        "created_at": iso(workspace.created_at),
        "updated_at": iso(workspace.updated_at),
        "session_count": workspace.session_count,
    }


def task_row(task) -> dict[str, object]:
    return {
        "task_id": task.task_id,
        "query": task.query,
        "name": task.name,
        "status": task.status,
        "provider": task.provider,
        "created_at": iso(task.created_at),
        "updated_at": iso(task.updated_at),
        "session_id": task.session_id,
        "model_id": task.model_id,
        "agent_id": task.agent_id,
        "model_name": task.model_name,
        "result": task.result,
        "event_count": task.event_count,
    }


def agent_row(agent) -> dict[str, object]:
    return {
        "agent_id": agent.agent_id,
        "name": agent.name,
        "icon": agent.icon,
        "description": agent.description,
        "system_prompt": agent.system_prompt,
        "tool_names": agent.tool_names,
        "skill_names": agent.skill_names,
        "mcp_servers": agent.mcp_servers,
        "is_builtin": agent.is_builtin,
        "created_at": iso(agent.created_at),
        "updated_at": iso(agent.updated_at),
    }


def provider_row(provider) -> dict[str, object]:
    """``api_key`` is deliberately absent: a fixture is a file in the repo, and the
    overview only ever shows a count, so carrying the credential buys nothing."""
    return {
        "provider_id": provider.provider_id,
        "name": provider.name,
        "protocol": provider.protocol,
        "base_url": provider.base_url,
        "rpm_limit": provider.rpm_limit,
        "model_count": provider.model_count,
        "created_at": iso(provider.created_at),
        "updated_at": iso(provider.updated_at),
    }


def model_row(model) -> dict[str, object]:
    return {
        "model_id": model.model_id,
        "name": model.name,
        "provider_id": model.provider_id,
        "provider_name": model.provider_name,
        "protocol": model.protocol,
        "base_url": model.base_url,
        "supports_tool_calls": model.supports_tool_calls,
        "supports_image_input": model.supports_image_input,
        "thinking_mode": model.thinking_mode,
        "max_input_tokens": model.max_input_tokens,
        "max_output_tokens": model.max_output_tokens,
        "created_at": iso(model.created_at),
        "updated_at": iso(model.updated_at),
    }


def mcp_row(server) -> dict[str, object]:
    return {
        "mcp_id": server.mcp_id,
        "name": server.name,
        "description": server.description,
        "transport": server.transport,
        "target": server.target,
        "created_at": iso(server.created_at),
        "updated_at": iso(server.updated_at),
    }


def memory_row(memory) -> dict[str, object]:
    return {
        "memory_id": memory.memory_id,
        "name": memory.name,
        "type": memory.type,
        "description": memory.description,
        "body": memory.body,
        "source_task_id": memory.source_task_id,
        "created_at": iso(memory.created_at),
        "updated_at": iso(memory.updated_at),
    }


def event_meta_row(event) -> dict[str, object]:
    """One event without its payload.

    ``data`` is left out on purpose: 7,681 events carry 154 MB of it (whole tool
    results, whole model responses), which is neither a fixture nor something the
    timeline shows. The metadata is what the transcript line is built from.
    """
    return {
        "event_id": event.event_id,
        "task_id": event.task_id,
        "timestamp": iso(event.timestamp),
        "category": event.category,
        "title": event.title,
        "source": event.source,
        "collapsed": event.collapsed,
    }


def main() -> int:
    here = Path(__file__).resolve().parent
    snapshot = here / "overview.sql"
    if not snapshot.exists():
        print(
            f"missing fixture snapshot: {snapshot}; "
            "run snapshot_overview_db.py first",
            file=sys.stderr,
        )
        return 1

    # The store's constructor migrates whatever database it opens, so it gets a
    # temporary copy rebuilt from the snapshot.
    with tempfile.TemporaryDirectory() as tmp:
        copy = Path(tmp) / "monitor_tasks.db"
        conn = sqlite3.connect(copy)
        try:
            with snapshot.open(encoding="utf-8", newline="") as handle:
                conn.executescript(handle.read())
        finally:
            conn.close()

        # ``dao.mcp`` builds its store at import time from ``dao.base.TASK_DB_PATH``
        # (whose default is the production file). Pointing the default at the
        # copy first means the import cannot touch the real database, and the
        # singleton then reads the copy.
        dao.base.TASK_DB_PATH = copy
        mcp_module = importlib.import_module("dao.mcp")
        registry_module = importlib.import_module("agent.tools.registry")

        assert mcp_module.mcp_store._db_path == copy, mcp_module.mcp_store._db_path

        store = _SqliteTaskStore(copy)
        try:
            sessions = store.list_sessions()
            workspaces = store.list_workspaces()
            tasks = store.list_tasks()
            by_session = {
                session.session_id: [task_row(task) for task in store.list_tasks(session.session_id)]
                for session in sessions
            }
            payload = {
                "_source": (
                    "dao.store._SqliteTaskStore on a copy of fixtures/overview.sql "
                    "(frozen monitor_tasks.db snapshot)"
                ),
                "sessions": [session_row(session) for session in sessions],
                "workspaces": [workspace_row(workspace) for workspace in workspaces],
                "tasks_all": [task_row(task) for task in tasks],
                "tasks_by_session": by_session,
                "agents": [agent_row(agent) for agent in store.list_agents()],
                "providers": [provider_row(p) for p in store.llm.list_providers()],
                "models": [model_row(model) for model in store.llm.list_models()],
                "mcp_servers": [mcp_row(server) for server in mcp_module.mcp_store.list_servers()],
                "tool_names": [
                    item["name"]
                    for item in registry_module.ToolRegistry().describe_tools()
                ],
            }
            # One list per task that has a log. `get_events` decodes every payload
            # (`json.loads` per row); only the metadata is kept, so the entities are
            # dropped as soon as a task's list is converted.
            events_payload = {
                "_source": "dao.store._SqliteTaskStore.get_events, payloads dropped",
                "events_by_task": {
                    task.task_id: [event_meta_row(event) for event in store.get_events(task.task_id)]
                    for task in tasks
                    if task.event_count
                },
            }

            # The switches are resolved by the startup loader, not by the store: its
            # clamp is the difference between "stored 0" and "shows 4000". That loader
            # reads ``commons.state.monitor_store``, which was built for the production
            # file when ``dao`` was imported, so point it at this store first — the
            # module exists for exactly this swap.
            state_module = importlib.import_module("commons.state")
            state_module.monitor_store = store
            admin_api = importlib.import_module("routes.admin_api")
            enabled, auto_extract, max_chars, source = admin_api._load_memory_config()
            memories = store.list_memories()
            memories_payload = {
                "_source": (
                    "dao.store._SqliteTaskStore.list_memories + "
                    "routes.admin_api._load_memory_config"
                ),
                "memories": [memory_row(memory) for memory in memories],
                "config": {
                    "enabled": enabled,
                    "auto_extract": auto_extract,
                    "max_prompt_chars": max_chars,
                    "source": source,
                    "total": len(memories),
                },
            }
        finally:
            store.close()
            # Windows refuses to unlink a file another handle still holds, and the
            # temporary directory is deleted when this block ends.
            mcp_module.mcp_store.close()

    out = here / "overview.json"
    out.write_text(json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8")
    print(
        f"wrote {out.name}: {len(payload['sessions'])} sessions, "
        f"{len(payload['workspaces'])} workspaces, {len(payload['tasks_all'])} tasks, "
        f"{len(payload['agents'])} agents, {len(payload['tool_names'])} tools, "
        f"{len(payload['models'])} models, {len(payload['providers'])} providers, "
        f"{len(payload['mcp_servers'])} mcp servers"
    )

    events_out = here / "events.json"
    events_out.write_text(json.dumps(events_payload, ensure_ascii=False, indent=1), encoding="utf-8")
    total = sum(len(items) for items in events_payload["events_by_task"].values())
    print(
        f"wrote {events_out.name}: {total} events across "
        f"{len(events_payload['events_by_task'])} tasks"
    )

    memories_out = here / "memories.json"
    memories_out.write_text(
        json.dumps(memories_payload, ensure_ascii=False, indent=1), encoding="utf-8"
    )
    print(
        f"wrote {memories_out.name}: {len(memories_payload['memories'])} memories, "
        f"config from {memories_payload['config']['source']}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
