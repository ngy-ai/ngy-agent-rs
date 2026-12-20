"""Capture what the real Python store does when it opens a fresh or old database.

`dao/schema.py::_init_schema` is the only place the whole schema is built:
tables, column backfills, the `models` -> `providers` + `models` split, the
default session, orphan-task assignment and the three built-in agents. Rust has
no Python server to prepare its database, so this fixture pins the exact
resulting columns, indexes, rows and migrations against the real
`_SqliteTaskStore`.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_schema.py

Ids and clocks created during initialization are masked (`<default>`,
`<provider:N>`, `<stamp>`); the legacy input SQL is kept verbatim so the Rust
test replays the same old database.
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

from dao.store import _SqliteTaskStore  # noqa: E402
from dao.mcp import _SqliteMcpServerStore  # noqa: E402

HERE = Path(__file__).resolve().parent

LEGACY_SQL = """
CREATE TABLE sessions (
    session_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE agents (
    agent_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    system_prompt TEXT NOT NULL DEFAULT '',
    tool_names TEXT,
    skill_names TEXT NOT NULL DEFAULT '[]',
    mcp_servers TEXT NOT NULL DEFAULT '[]',
    is_builtin INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE tasks (
    task_id TEXT PRIMARY KEY,
    query TEXT NOT NULL,
    provider TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    mode TEXT NOT NULL DEFAULT 'build'
);
CREATE TABLE schedules (
    schedule_id TEXT PRIMARY KEY,
    name TEXT NOT NULL DEFAULT '',
    cron TEXT NOT NULL,
    prompt TEXT NOT NULL,
    agent_id TEXT NOT NULL DEFAULT 'build',
    model_id TEXT,
    workspace_id TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    recurring INTEGER NOT NULL DEFAULT 1,
    last_fired TEXT,
    last_run_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE models (
    model_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    provider TEXT,
    base_url TEXT,
    api_key TEXT,
    supports_tool_calls INTEGER NOT NULL DEFAULT 1,
    supports_image_input INTEGER NOT NULL DEFAULT 0,
    thinking_mode INTEGER NOT NULL DEFAULT 0,
    max_input_tokens INTEGER NOT NULL DEFAULT 0,
    max_output_tokens INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
INSERT INTO sessions (session_id, name, created_at, updated_at)
VALUES ('s1', 'Old Session', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
INSERT INTO agents (agent_id, name, description, system_prompt, tool_names,
                    skill_names, mcp_servers, is_builtin, created_at, updated_at)
VALUES ('build', 'Build', 'old build', 'old prompt', NULL, '[]', '[]', 1,
        '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
INSERT INTO agents (agent_id, name, description, system_prompt, tool_names,
                    skill_names, mcp_servers, is_builtin, created_at, updated_at)
VALUES ('custom', 'Custom', 'kept', 'kept', '["read_file"]', '[]', '[]', 0,
        '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
INSERT INTO tasks (task_id, query, provider, status, created_at, updated_at, mode)
VALUES ('t1', 'first', 'openai', 'success', '2026-01-01T00:00:01+00:00',
        '2026-01-01T00:00:01+00:00', 'ask');
INSERT INTO tasks (task_id, query, provider, status, created_at, updated_at, mode)
VALUES ('t2', 'second', 'openai', 'success', '2026-01-01T00:00:02+00:00',
        '2026-01-01T00:00:02+00:00', 'plan');
INSERT INTO schedules (schedule_id, name, cron, prompt, agent_id, enabled, recurring,
                       created_at, updated_at)
VALUES ('sc1', 'nightly', '0 9 * * *', 'run', 'build', 1, 1,
        '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
INSERT INTO models (model_id, name, provider, base_url, api_key, supports_tool_calls,
                    supports_image_input, thinking_mode, max_input_tokens,
                    max_output_tokens, created_at, updated_at)
VALUES ('m1', 'gpt-a', 'OpenAI', 'http://x/v1', 'k1', 1, 1, 0, 100, 50,
        '2026-01-01T00:00:01+00:00', '2026-01-01T00:00:01+00:00');
INSERT INTO models (model_id, name, provider, base_url, api_key, supports_tool_calls,
                    supports_image_input, thinking_mode, max_input_tokens,
                    max_output_tokens, created_at, updated_at)
VALUES ('m2', 'gpt-b', 'openai', 'http://x/v1', 'k1', 0, 0, 1, 0, 0,
        '2026-01-01T00:00:02+00:00', '2026-01-01T00:00:02+00:00');
INSERT INTO models (model_id, name, provider, base_url, api_key, supports_tool_calls,
                    supports_image_input, thinking_mode, max_input_tokens,
                    max_output_tokens, created_at, updated_at)
VALUES ('m3', 'claude-x', 'claude', NULL, NULL, 1, 0, 0, 200000, 8192,
        '2026-01-01T00:00:03+00:00', '2026-01-01T00:00:03+00:00');
INSERT INTO models (model_id, name, provider, base_url, api_key, supports_tool_calls,
                    supports_image_input, thinking_mode, max_input_tokens,
                    max_output_tokens, created_at, updated_at)
VALUES ('m4', 'local', NULL, '', '', 1, 0, 0, 0, 0,
        '2026-01-01T00:00:04+00:00', '2026-01-01T00:00:04+00:00');
"""


def tables(conn: sqlite3.Connection) -> dict[str, list[list]]:
    names = [
        row[0]
        for row in conn.execute(
            "SELECT name FROM sqlite_master WHERE type='table' "
            "AND name NOT LIKE 'sqlite_%' ORDER BY name"
        )
    ]
    out: dict[str, list[list]] = {}
    for name in names:
        columns = []
        for row in conn.execute(f"PRAGMA table_info({name})"):
            columns.append([row[1], row[2], row[3], row[4], row[5]])
        out[name] = columns
    return out


def indexes(conn: sqlite3.Connection) -> list[str]:
    return [
        row[0]
        for row in conn.execute(
            "SELECT name FROM sqlite_master WHERE type='index' "
            "AND name NOT LIKE 'sqlite_%' ORDER BY name"
        )
    ]


def agents(conn: sqlite3.Connection) -> list[dict]:
    rows = conn.execute(
        "SELECT agent_id, name, icon, description, system_prompt, tool_names, "
        "skill_names, mcp_servers, is_builtin FROM agents ORDER BY agent_id"
    ).fetchall()
    return [
        {
            "agent_id": row[0],
            "name": row[1],
            "icon": row[2],
            "description": row[3],
            "system_prompt": row[4],
            "tool_names": row[5],
            "skill_names": row[6],
            "mcp_servers": row[7],
            "is_builtin": row[8],
        }
        for row in rows
    ]


def fresh_state(conn: sqlite3.Connection) -> dict:
    sessions = conn.execute(
        "SELECT name, workspace_id FROM sessions ORDER BY created_at ASC"
    ).fetchall()
    return {
        "tables": tables(conn),
        "indexes": indexes(conn),
        "sessions": [list(row) for row in sessions],
        "agents": agents(conn),
    }


def legacy_state(conn: sqlite3.Connection) -> dict:
    default_session = conn.execute(
        "SELECT session_id FROM sessions ORDER BY created_at ASC LIMIT 1"
    ).fetchone()[0]
    sessions = conn.execute(
        "SELECT session_id, name, workspace_id FROM sessions ORDER BY created_at ASC"
    ).fetchall()
    session_names = {row[0]: ("<default>" if row[0] == default_session else row[0]) for row in sessions}
    tasks = conn.execute(
        "SELECT task_id, agent_id, session_id, model_id, result, name, resume_count "
        "FROM tasks ORDER BY task_id"
    ).fetchall()
    providers = conn.execute(
        "SELECT provider_id, name, protocol, base_url, api_key, rpm_limit "
        "FROM providers ORDER BY rowid"
    ).fetchall()
    provider_ids = {row[0]: f"<provider:{index}>" for index, row in enumerate(providers)}
    models = conn.execute(
        "SELECT model_id, name, provider_id, supports_tool_calls, supports_image_input, "
        "thinking_mode, max_input_tokens, max_output_tokens FROM models ORDER BY model_id"
    ).fetchall()
    schedules = conn.execute(
        "SELECT schedule_id, permission_mode FROM schedules ORDER BY schedule_id"
    ).fetchall()
    return {
        "tables": tables(conn),
        "indexes": indexes(conn),
        "sessions": [
            [session_names[row[0]], row[1], row[2]] for row in sessions
        ],
        "tasks": [
            [
                row[0],
                row[1],
                session_names.get(row[2], row[2]),
                row[3],
                row[4],
                row[5],
                row[6],
            ]
            for row in tasks
        ],
        "agents": agents(conn),
        "providers": [
            [provider_ids[row[0]], row[1], row[2], row[3], row[4], row[5]]
            for row in providers
        ],
        "models": [
            [
                row[0],
                row[1],
                provider_ids.get(row[2], row[2]),
                row[3],
                row[4],
                row[5],
                row[6],
                row[7],
            ]
            for row in models
        ],
        "schedules": [list(row) for row in schedules],
    }


def main() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        fresh_path = Path(tmp) / "fresh.db"
        store = _SqliteTaskStore(fresh_path)
        mcp = _SqliteMcpServerStore(fresh_path)
        mcp.close()
        fresh = fresh_state(store._conn)
        store._init_schema()
        idempotent = {
            "sessions": store._conn.execute("SELECT COUNT(*) FROM sessions").fetchone()[0],
            "agents": store._conn.execute("SELECT COUNT(*) FROM agents").fetchone()[0],
        }
        store.close()

        legacy_path = Path(tmp) / "legacy.db"
        raw = sqlite3.connect(legacy_path)
        raw.executescript(LEGACY_SQL)
        raw.commit()
        raw.close()
        store = _SqliteTaskStore(legacy_path)
        mcp = _SqliteMcpServerStore(legacy_path)
        mcp.close()
        legacy = legacy_state(store._conn)
        store.close()

    payload = {
        "fresh": fresh,
        "legacy_sql": LEGACY_SQL.strip(),
        "legacy": legacy,
        "idempotent": idempotent,
    }
    (HERE / "schema.json").write_text(
        json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8"
    )
    print("wrote schema.json")


if __name__ == "__main__":
    main()
