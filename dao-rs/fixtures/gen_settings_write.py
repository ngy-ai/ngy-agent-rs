"""Dump what the five global-config **writes** accept, reject and leave behind.

`gen_settings.py` pins the read side of these panels. This half is about the
rules the write side adds, and there are three layers of them:

* **The request schema** (`commons/schemas/config.py`): retention has a floor of
  0, the step cap is 1–10000, the AGENTS.md byte cap is 1024–1048576, and a
  missing `enabled` is not a default. Those rejections never reach the route,
  so they are a 422 and the detail is pydantic's.
* **The route** (`routes/admin_api.py`): a permission mode is matched against
  the enum exactly — no trimming, no dash folding — and a translation model id
  that names no row is refused rather than stored. Those are 400s with a
  sentence the page shows verbatim.
* **The setter** (`dao/settings.py`): what actually lands in `settings`, which
  for AGENTS.md is one JSON row holding both fields.

Each case sends a real HTTP request through a `TestClient` built around the real
router, against a fresh temporary database with `state.monitor_store` pointed at
it. So an accepted case records the response the page would receive, the row the
setter wrote, and what the startup loaders answer **after** the write — the last
one being the check that the response and the database agree.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_settings_write.py
"""

from __future__ import annotations

import json
import os
import shutil
import sys
import tempfile
from pathlib import Path
from typing import Any

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi import FastAPI  # noqa: E402
from fastapi.testclient import TestClient  # noqa: E402

import dao.base  # noqa: E402
from agent.agent_loop import DEFAULT_MAX_STEPS  # noqa: E402
from agent.agents_md import DEFAULT_MAX_BYTES as AGENTS_MD_DEFAULT_BYTES  # noqa: E402
from agent.tools.permissions import PermissionMode  # noqa: E402
from dao import TASK_RETENTION_DEFAULT_DAYS  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("settings_write.json")

MODEL_ID = "model-fixture-0001"
MODEL_NAME = "fixture-translator"

# One case is one request. `body` is the JSON the page would send; `body` absent
# means "the request has no body at all", which is how `None` and "missing field"
# stay distinguishable.
CASES: list[dict[str, Any]] = [
    # ---------------------------------------------------------- retention
    {"label": "retention 30 days", "path": "/api/admin/retention", "body": {"retention_days": 30}},
    {"label": "retention zero keeps all", "path": "/api/admin/retention", "body": {"retention_days": 0}},
    {"label": "retention large", "path": "/api/admin/retention", "body": {"retention_days": 99999}},
    {"label": "retention negative", "path": "/api/admin/retention", "body": {"retention_days": -1}},
    {"label": "retention numeric string", "path": "/api/admin/retention", "body": {"retention_days": "7"}},
    {"label": "retention fraction", "path": "/api/admin/retention", "body": {"retention_days": 3.5}},
    {"label": "retention missing field", "path": "/api/admin/retention", "body": {}},
    # ---------------------------------------------------------- max steps
    {"label": "steps 42", "path": "/api/admin/max-steps", "body": {"max_steps": 42}},
    {"label": "steps at the floor", "path": "/api/admin/max-steps", "body": {"max_steps": 1}},
    {"label": "steps at the cap", "path": "/api/admin/max-steps", "body": {"max_steps": 10000}},
    {"label": "steps below the floor", "path": "/api/admin/max-steps", "body": {"max_steps": 0}},
    {"label": "steps above the cap", "path": "/api/admin/max-steps", "body": {"max_steps": 10001}},
    {"label": "steps numeric string", "path": "/api/admin/max-steps", "body": {"max_steps": "50"}},
    {"label": "steps boolean", "path": "/api/admin/max-steps", "body": {"max_steps": True}},
    # ---------------------------------------------------------- agents.md
    {
        "label": "agents md off at 4096",
        "path": "/api/admin/agents-md",
        "body": {"enabled": False, "max_bytes": 4096},
    },
    {
        "label": "agents md at the byte floor",
        "path": "/api/admin/agents-md",
        "body": {"enabled": True, "max_bytes": 1024},
    },
    {
        "label": "agents md at the byte cap",
        "path": "/api/admin/agents-md",
        "body": {"enabled": False, "max_bytes": 1048576},
    },
    {
        "label": "agents md below the byte floor",
        "path": "/api/admin/agents-md",
        "body": {"enabled": True, "max_bytes": 1023},
    },
    {
        "label": "agents md above the byte cap",
        "path": "/api/admin/agents-md",
        "body": {"enabled": True, "max_bytes": 1048577},
    },
    {
        "label": "agents md without enabled",
        "path": "/api/admin/agents-md",
        "body": {"max_bytes": 2048},
    },
    {
        "label": "agents md enabled as a string",
        "path": "/api/admin/agents-md",
        "body": {"enabled": "false", "max_bytes": 2048},
    },
    # ---------------------------------------------------------- permission mode
    {"label": "permission ask", "path": "/api/admin/permission-mode", "body": {"mode": "ask"}},
    {
        "label": "permission auto approve",
        "path": "/api/admin/permission-mode",
        "body": {"mode": "auto_approve"},
    },
    {"label": "permission deny all", "path": "/api/admin/permission-mode", "body": {"mode": "deny_all"}},
    {"label": "permission upper case", "path": "/api/admin/permission-mode", "body": {"mode": "ASK"}},
    {
        "label": "permission dashed spelling",
        "path": "/api/admin/permission-mode",
        "body": {"mode": "auto-approve"},
    },
    {"label": "permission unknown", "path": "/api/admin/permission-mode", "body": {"mode": "yolo"}},
    {"label": "permission empty", "path": "/api/admin/permission-mode", "body": {"mode": ""}},
    {"label": "permission padded", "path": "/api/admin/permission-mode", "body": {"mode": " ask "}},
    {"label": "permission missing field", "path": "/api/admin/permission-mode", "body": {}},
    # ---------------------------------------------------------- translation
    {
        "label": "translation existing model",
        "path": "/api/admin/translation",
        "body": {"model_id": "<model>"},
    },
    {"label": "translation empty turns it off", "path": "/api/admin/translation", "body": {"model_id": ""}},
    {"label": "translation blank turns it off", "path": "/api/admin/translation", "body": {"model_id": "   "}},
    {
        "label": "translation padded id",
        "path": "/api/admin/translation",
        "body": {"model_id": "  <model>  "},
    },
    {"label": "translation unknown model", "path": "/api/admin/translation", "body": {"model_id": "nope"}},
    {"label": "translation missing field", "path": "/api/admin/translation", "body": {}},
    {"label": "translation null", "path": "/api/admin/translation", "body": {"model_id": None}},
]


def fresh_store(path: Path) -> _SqliteTaskStore:
    """A database with the schema and the one model the translation cases name."""
    store = _SqliteTaskStore(path)
    store._conn.execute(
        """
        INSERT INTO models (model_id, name, provider_id, supports_tool_calls,
                            supports_image_input, thinking_mode, max_input_tokens,
                            max_output_tokens, created_at, updated_at)
        VALUES (?, ?, 'provider-fixture', 1, 0, 0, 0, 0, ?, ?)
        """,
        (MODEL_ID, MODEL_NAME, "2026-12-11T02:00:00+00:00", "2026-12-11T02:00:00+00:00"),
    )
    store._conn.commit()
    return store


def reset_state(state_module: Any) -> None:
    """Put the live state back to its startup answers before each case.

    The routes read `commons.state` for the response, and a rejected case leaves
    it untouched — so without this reset, case N+1 would report case N's value
    and the fixture would be recording its own history.
    """
    state_module.agent_max_steps = DEFAULT_MAX_STEPS
    state_module.agent_max_steps_source = "default"
    state_module.agents_md_enabled = True
    state_module.agents_md_max_bytes = AGENTS_MD_DEFAULT_BYTES
    state_module.agents_md_source = "default"
    state_module.permission_mode = PermissionMode.ASK
    state_module.permission_mode_source = "env"
    state_module.translation_model_id = ""
    state_module.translation_model_source = "default"
    state_module.task_retention_days = TASK_RETENTION_DEFAULT_DAYS
    state_module.task_retention_source = "default"


def rows(store: _SqliteTaskStore) -> dict[str, str]:
    """Every `settings` row, so the test can see exactly what the setter stored."""
    return {
        str(key): str(value)
        for key, value in store._conn.execute("SELECT key, value FROM settings ORDER BY key")
    }


def after(admin_api: Any, store: _SqliteTaskStore) -> dict[str, Any]:
    """What the startup loaders answer once the write is done.

    The loaders are the page's real source of truth on the next launch, so this
    is the check that a write and its response describe the same database.
    """
    steps, steps_source = admin_api._load_agent_max_steps_config()
    agents_md, agents_md_source = admin_api._load_agents_md_config()
    mode, mode_source = admin_api._load_permission_mode_config()
    model_id, translation_source = admin_api._load_translation_config()
    days, retention_source = admin_api._load_task_retention_config()
    model = store.llm.get_model(model_id) if model_id else None
    return {
        "max_steps": {"max_steps": steps, "source": steps_source},
        "agents_md": {
            "enabled": agents_md.enabled,
            "max_bytes": agents_md.max_bytes,
            "source": agents_md_source,
        },
        "permission_mode": {"mode": mode.value, "source": mode_source},
        "translation": {
            "model_id": model_id,
            "model_name": str((model or {}).get("name") or ""),
            "source": translation_source,
        },
        "retention": {"retention_days": days, "retention_source": retention_source},
    }


def detail_of(response: Any) -> Any:
    """The error body, flattened to what a page would show.

    A pydantic rejection carries a list of per-field objects; the message text is
    the only part a page can print, and it is stable across pydantic versions.
    A route rejection carries a single sentence, which is copied verbatim.
    """
    try:
        detail = response.json().get("detail")
    except ValueError:
        return response.text
    if isinstance(detail, list):
        return [item.get("msg") for item in detail if isinstance(item, dict)]
    return detail


def main() -> int:
    # `ignore_cleanup_errors` because the import-time store holds the copy of the
    # production database; a Windows handle left open is not worth failing over.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        copy = Path(tmp) / "monitor_tasks.db"
        shutil.copyfile(ROOT / "monitor_tasks.db", copy)
        dao.base.TASK_DB_PATH = copy

        import importlib

        admin_api = importlib.import_module("routes.admin_api")
        state_module = importlib.import_module("commons.state")

        app = FastAPI()
        app.include_router(admin_api.router)
        client = TestClient(app)

        saved_env = os.environ.get("PERMISSION_MODE")
        os.environ.pop("PERMISSION_MODE", None)
        cases: list[dict[str, Any]] = []
        try:
            with client:
                for index, case in enumerate(CASES):
                    store = fresh_store(Path(tmp) / f"case{index}.db")
                    state_module.monitor_store = store
                    reset_state(state_module)
                    # A value may be the placeholder, or the placeholder with the
                    # padding a case is asking about (`"  <model>  "`) — the point of
                    # that case is what the route does with the spaces, not with an
                    # id that names nothing.
                    request_body = {
                        key: (
                            value.replace("<model>", MODEL_ID)
                            if isinstance(value, str) and "<model>" in value
                            else value
                        )
                        for key, value in case["body"].items()
                    }
                    response = client.put(case["path"], json=request_body)
                    entry: dict[str, Any] = {
                        "label": case["label"],
                        "path": case["path"],
                        "request": request_body,
                        "status": response.status_code,
                    }
                    if response.status_code == 200:
                        entry["response"] = response.json()
                        entry["rows"] = rows(store)
                        entry["after"] = after(admin_api, store)
                    else:
                        entry["detail"] = detail_of(response)
                        entry["rows"] = rows(store)
                    cases.append(entry)
                    store.close()
        finally:
            if saved_env is None:
                os.environ.pop("PERMISSION_MODE", None)
            else:
                os.environ["PERMISSION_MODE"] = saved_env

        payload = {
            "model": {"model_id": MODEL_ID, "name": MODEL_NAME},
            "defaults": {
                "max_steps": DEFAULT_MAX_STEPS,
                "agents_md_max_bytes": AGENTS_MD_DEFAULT_BYTES,
                "permission_mode": PermissionMode.ASK.value,
                "retention_days": TASK_RETENTION_DEFAULT_DAYS,
            },
            "cases": cases,
        }
        out = ROOT / "rust" / "dao-rs" / "fixtures" / "settings_write.json"
        out.write_text(json.dumps(payload, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
        print(f"wrote {out} ({len(cases)} cases)")
        return 0


if __name__ == "__main__":
    raise SystemExit(main())
