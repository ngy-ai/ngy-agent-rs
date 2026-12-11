"""Dump the global-config page's five answers, resolved by the real loaders.

The page is five panels, and each panel is a `settings` row turned into a value plus a
**source** (`database` / `default` / `env`). The source is a fourth answer beside
`memory_config` and `skills_roots`, and it is the part a port gets wrong most quietly:
a row that exists but is unreadable still reports `default`, while a row holding an
empty string falls through to the environment and reports `env`. So the fixture asks
the real `_load_*` functions, in `routes/admin_api.py`, rather than re-deriving what
they should say.

Every case is its own database. The fallbacks key off "row absent" versus "row present
but unreadable", so one shared database would let a case inherit the previous one's
rows. The rows are written through the connection (not the setters) because half the
cases are strings the setters would never produce: broken JSON, a mode nobody spells
that way, a number with underscores in it. `settings.value` is `TEXT NOT NULL`, so a
NULL column is not among them.

Run from the repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_settings.py
"""

from __future__ import annotations

import importlib
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path
from typing import Any

# Taken from the working directory, not from this file: the file lives under a
# junction (`<repo>/rust` -> the Rust repo), so resolving it walks out of the
# repository entirely.
ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

import dao.base  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

# The model the translation cases point at. A fixed id, not a generated one: the
# fixture is a file in the repo, and a uuid would rewrite every translation case on
# every run. The row is inserted straight into each case's database (see
# `write_rows`), because a model created through the store would land in one file
# while the cases read another.
MODEL_ID = "model-fixture-0001"
MODEL_NAME = "fixture-translator"

# `settings.key` → the string the row holds, or `None` for a NULL column. A key that
# is absent is simply missing from the dict, which is a different thing.
CASES: list[dict[str, Any]] = [
    {
        "label": "nothing stored",
        "settings": {},
        "env": {},
    },
    {
        "label": "every row set",
        "settings": {
            "agent_max_steps": "42",
            "agents_md_config": json.dumps({"enabled": False, "max_bytes": 4096}),
            "permission_mode": "deny_all",
            "translation_model_id": "<model>",
            "task_retention_days": "30",
        },
        "env": {},
    },
    {
        "label": "steps above the cap",
        "settings": {"agent_max_steps": "99999"},
        "env": {},
    },
    {
        "label": "steps at zero",
        "settings": {"agent_max_steps": "0"},
        "env": {},
    },
    {
        "label": "steps negative",
        "settings": {"agent_max_steps": "-7"},
        "env": {},
    },
    {
        "label": "steps not a number",
        "settings": {"agent_max_steps": "many"},
        "env": {},
    },
    {
        # `int()` accepts surrounding whitespace and single underscores between
        # digits; a port that used `str::parse` would call this row unreadable.
        "label": "steps padded with an underscore",
        "settings": {"agent_max_steps": " 1_000 "},
        "env": {},
    },
    {
        "label": "agents md zero bytes",
        "settings": {"agents_md_config": json.dumps({"enabled": True, "max_bytes": 0})},
        "env": {},
    },
    {
        # `enabled` is absent, and `payload.get("enabled", True)` keeps the feature on.
        "label": "agents md below the floor",
        "settings": {"agents_md_config": json.dumps({"max_bytes": 512})},
        "env": {},
    },
    {
        "label": "agents md above the cap",
        "settings": {"agents_md_config": json.dumps({"max_bytes": 9999999})},
        "env": {},
    },
    {
        "label": "agents md negative bytes",
        "settings": {"agents_md_config": json.dumps({"max_bytes": -1})},
        "env": {},
    },
    {
        "label": "agents md unreadable bytes",
        "settings": {"agents_md_config": json.dumps({"max_bytes": "big"})},
        "env": {},
    },
    {
        # `bool(0)` is false, and the source is still `database`.
        "label": "agents md enabled falsy",
        "settings": {"agents_md_config": json.dumps({"enabled": 0, "max_bytes": 2048})},
        "env": {},
    },
    {
        # `_get_json_setting` answers None for bad JSON, so this reads as "never
        # saved" — the source says `default`, not `database`.
        "label": "agents md broken json",
        "settings": {"agents_md_config": "{not json"},
        "env": {},
    },
    {
        "label": "agents md not an object",
        "settings": {"agents_md_config": "[1, 2]"},
        "env": {},
    },
    {
        # An empty object is a readable row: defaults for both fields, source database.
        "label": "agents md empty object",
        "settings": {"agents_md_config": "{}"},
        "env": {},
    },
    {
        "label": "permission mode from the environment",
        "settings": {},
        "env": {"PERMISSION_MODE": "AUTO-APPROVE"},
    },
    {
        "label": "permission mode with no environment",
        "settings": {},
        "env": {},
    },
    {
        # The stored row wins over the environment, which is the whole point of the
        # source column.
        "label": "permission mode stored wins",
        "settings": {"permission_mode": "ask"},
        "env": {"PERMISSION_MODE": "deny_all"},
    },
    {
        "label": "permission mode odd spelling",
        "settings": {"permission_mode": " Deny-All "},
        "env": {},
    },
    {
        "label": "permission mode unknown",
        "settings": {"permission_mode": "yolo"},
        "env": {},
    },
    {
        # An empty row is `None` to `get_permission_mode`, so the env fallback runs
        # and the source says `env`.
        "label": "permission mode blank row",
        "settings": {"permission_mode": "   "},
        "env": {"PERMISSION_MODE": "auto_approve"},
    },
    {
        "label": "translation absent",
        "settings": {},
        "env": {},
    },
    {
        # A stored id whose model is gone is reported as "not configured".
        "label": "translation deleted model",
        "settings": {"translation_model_id": "model-that-was-deleted"},
        "env": {},
    },
    {
        "label": "translation existing model",
        "settings": {"translation_model_id": "<model>"},
        "env": {},
    },
    {
        "label": "translation empty row",
        "settings": {"translation_model_id": "   "},
        "env": {},
    },
    {
        "label": "retention stored",
        "settings": {"task_retention_days": "30"},
        "env": {},
    },
    {
        "label": "retention zero",
        "settings": {"task_retention_days": "0"},
        "env": {},
    },
    {
        "label": "retention unreadable",
        "settings": {"task_retention_days": "abc"},
        "env": {},
    },
    {
        "label": "retention negative",
        "settings": {"task_retention_days": "-5"},
        "env": {},
    },
]


def write_rows(store: _SqliteTaskStore, settings: dict[str, Any], model_id: str) -> None:
    """Put exactly these rows in the case's database, plus the translation model.

    `settings.value` is `TEXT NOT NULL` in `dao/schema.py`, so a NULL column is not a
    state this database can hold — which is why no case asks for one. The values here
    are still written through the connection rather than the setters: half of them are
    strings the setters would never produce (broken JSON, a mode nobody spells that
    way, a number with underscores in it).
    """
    # Every case gets the model, whether or not it names it: a case that stores a model
    # id is asking "is this id still resolvable", and the answer must not depend on
    # which case ran before it.
    store._conn.execute(
        """
        INSERT INTO models (model_id, name, provider_id, supports_tool_calls,
                            supports_image_input, thinking_mode, max_input_tokens,
                            max_output_tokens, created_at, updated_at)
        VALUES (?, ?, 'provider-fixture', 1, 0, 0, 0, 0, ?, ?)
        """,
        (model_id, MODEL_NAME, "2026-12-11T02:00:00+00:00", "2026-12-11T02:00:00+00:00"),
    )
    for key, value in settings.items():
        if isinstance(value, str) and value == "<model>":
            value = model_id
        store._conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?)",
            (key, value, "2026-12-11T02:00:00+00:00"),
        )
    store._conn.commit()


def answer(admin_api: Any, store: _SqliteTaskStore) -> dict[str, Any]:
    """Ask the five loaders, exactly as startup asks them."""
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


def with_env(values: dict[str, str]) -> dict[str, str | None]:
    """Set `PERMISSION_MODE` for one case and return what has to be put back."""
    saved = {"PERMISSION_MODE": os.environ.get("PERMISSION_MODE")}
    os.environ.pop("PERMISSION_MODE", None)
    for key, value in values.items():
        os.environ[key] = value
    return saved


def restore_env(saved: dict[str, str | None]) -> None:
    for key, value in saved.items():
        if value is None:
            os.environ.pop(key, None)
        else:
            os.environ[key] = value


def main() -> int:
    # `ignore_cleanup_errors` because the import-time store still holds the copy of
    # the production database: the answers are written before the folder is removed,
    # and a Windows handle left open is not worth failing the script over.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        # The app builds its own store at import time; pointing the path at a copy
        # first keeps the production database out of this script's hands.
        copy = Path(tmp) / "monitor_tasks.db"
        shutil.copyfile(ROOT / "monitor_tasks.db", copy)
        dao.base.TASK_DB_PATH = copy

        admin_api = importlib.import_module("routes.admin_api")
        state_module = importlib.import_module("commons.state")

        # The model every translation case resolves against; `write_rows` inserts it
        # into each case's database under this fixed id.
        model_id = MODEL_ID
        models = [{"model_id": model_id, "name": MODEL_NAME}]

        cases: list[dict[str, Any]] = []
        for index, case in enumerate(CASES):
            path = Path(tmp) / f"case{index}.db"
            store = _SqliteTaskStore(path)
            write_rows(store, case["settings"], model_id)
            state_module.monitor_store = store
            saved = with_env(case["env"])
            try:
                result = answer(admin_api, store)
            finally:
                restore_env(saved)
                store.close()
            cases.append(
                {
                    "label": case["label"],
                    # The model id is generated, so the placeholder is resolved here
                    # rather than left for the test to guess.
                    "settings": {
                        key: (model_id if value == "<model>" else value)
                        for key, value in case["settings"].items()
                    },
                    "env": case["env"],
                    "expected": result,
                }
            )

        payload = {
            "models": models,
            "cases": cases,
        }
        out = ROOT / "rust" / "dao-rs" / "fixtures" / "settings.json"
        out.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {out} ({len(cases)} cases)")
        return 0


if __name__ == "__main__":
    raise SystemExit(main())
