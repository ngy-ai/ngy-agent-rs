"""Dump what `PUT /api/admin/skills-roots` accepts, rejects and leaves behind.

`gen_skills.py` pins the **read** side: the three shapes a stored row can have and
the file scan over them. This half is about the one write, and it has three
layers the page cannot see from outside:

* **The schema** (`SkillsRootsUpdateRequest`): each `path` is 1–1024 characters
  and a missing `roots` defaults to `[]`. Those rejections never reach the route.
* **The route** (`routes/agent_api.py`): `normalize_skills_roots` drops blank and
  duplicate paths and keeps exactly one default; if nothing survives, the answer
  is 400 with one sentence.
* **The setter** (`dao/settings.py`): one `settings` row holding
  `{"roots": [...]}`, written by `json.dumps` with its default separators.

Each case sends a real request through a `TestClient` around the real router,
against a fresh temporary database. `SKILLS_ROOT` is cleared for the duration:
every accepted case stores a row, which wins over the variable anyway, and a
case that is refused must not be able to fall back to whatever this machine has
set.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_skills_roots_write.py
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
from dao.store import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("skills_roots_write.json")

# The schema's two path bounds, one character either side.
AT_THE_CAP = "a" * 1024
OVER_THE_CAP = "b" * 1025

# `body` is the JSON the page would send. `legacy` names a `skills_root` row to
# plant first, so the case can show whether the new row buries it or leaves it.
CASES: list[dict[str, Any]] = [
    # ------------------------------------------------------------ accepted
    {"label": "single root, no flag", "body": {"roots": [{"path": "E:/skills"}]}},
    {
        "label": "single root, marked default",
        "body": {"roots": [{"path": "E:/skills", "is_default": True}]},
    },
    {"label": "path is trimmed", "body": {"roots": [{"path": "  E:/skills  "}]}},
    {
        "label": "missing is_default defaults to false, then the first is promoted",
        "body": {"roots": [{"path": "E:/skills"}]},
    },
    {
        "label": "two roots, none marked",
        "body": {"roots": [{"path": "E:/a"}, {"path": "E:/b"}]},
    },
    {
        "label": "two roots, both marked",
        "body": {
            "roots": [
                {"path": "E:/a", "is_default": True},
                {"path": "E:/b", "is_default": True},
            ]
        },
    },
    {
        "label": "two roots, the second marked",
        "body": {"roots": [{"path": "E:/a"}, {"path": "E:/b", "is_default": True}]},
    },
    {
        "label": "case-insensitive duplicate keeps the first spelling",
        "body": {
            "roots": [
                {"path": "E:/Skills"},
                {"path": "e:/skills", "is_default": True},
            ]
        },
    },
    {
        "label": "separator duplicate",
        "body": {
            "roots": [
                {"path": "E:/skills"},
                {"path": "E:\\skills\\", "is_default": True},
            ]
        },
    },
    {
        "label": "dot segment duplicate",
        "body": {"roots": [{"path": "E:/skills"}, {"path": "E:/skills/."}]},
    },
    {
        "label": "exact duplicate keeps the first",
        "body": {
            "roots": [
                {"path": "E:/skills", "is_default": True},
                {"path": "E:/skills"},
            ]
        },
    },
    {
        "label": "blank entry between two roots",
        "body": {"roots": [{"path": "E:/a"}, {"path": " "}, {"path": "E:/b"}]},
    },
    {"label": "path at 1024 chars", "body": {"roots": [{"path": AT_THE_CAP}]}},
    # `json.dumps` defaults to `ensure_ascii=True`, so a Chinese folder is stored as
    # `\uXXXX` escapes even though the page shows the characters.
    {"label": "chinese path is escaped", "body": {"roots": [{"path": "E:/技能库"}]}},
    {
        "label": "chinese duplicate still folds",
        "body": {"roots": [{"path": "E:/技能库"}, {"path": "e:/技能库", "is_default": True}]},
    },
    {
        "label": "is_default as yes",
        "body": {"roots": [{"path": "E:/skills", "is_default": "yes"}]},
    },
    {
        "label": "is_default as 1",
        "body": {"roots": [{"path": "E:/skills", "is_default": 1}]},
    },
    {
        "label": "legacy row is replaced",
        "body": {"roots": [{"path": "E:/new"}]},
        "legacy": "E:/legacy",
    },
    {
        "label": "legacy row stays when the list is empty of legacy paths",
        "body": {"roots": [{"path": "E:/only"}]},
        "legacy": "E:/legacy",
    },
    # ------------------------------------------------------------ refused
    {"label": "empty list", "body": {"roots": []}},
    {"label": "missing roots key", "body": {}},
    {"label": "roots is null", "body": {"roots": None}},
    {"label": "roots is not a list", "body": {"roots": "E:/skills"}},
    {"label": "entry is not an object", "body": {"roots": ["E:/skills"]}},
    {"label": "empty path", "body": {"roots": [{"path": ""}]}},
    {"label": "blank path only", "body": {"roots": [{"path": "   "}]}},
    {
        "label": "one empty path among valid ones",
        "body": {"roots": [{"path": "E:/skills"}, {"path": ""}]},
    },
    {"label": "path at 1025 chars", "body": {"roots": [{"path": OVER_THE_CAP}]}},
    {"label": "path missing", "body": {"roots": [{"is_default": True}]}},
]


def fresh_store(directory: Path) -> _SqliteTaskStore:
    """A new database with the real schema and nothing in it."""
    return _SqliteTaskStore(directory / "monitor_tasks.db")


def detail_of(response: Any) -> Any:
    """The error body, flattened to what a page would show.

    A pydantic rejection carries a list of per-field objects; the message text is
    the only part a page can print. A route rejection carries a single sentence.
    """
    try:
        detail = response.json().get("detail")
    except ValueError:
        return response.text
    if isinstance(detail, list):
        return [item.get("msg") for item in detail if isinstance(item, dict)]
    return detail


def fields_of(response: Any) -> list[str]:
    """The last `loc` of every pydantic complaint, sorted and de-duplicated.

    `loc[-1]` is what the page would point at ("path"), except where the list
    itself is wrong and pydantic names the index instead.
    """
    try:
        detail = response.json().get("detail")
    except ValueError:
        return []
    if not isinstance(detail, list):
        return []
    return sorted({str(item["loc"][-1]) for item in detail if isinstance(item, dict)})


def skill_rows(store: _SqliteTaskStore) -> dict[str, str]:
    """Every `settings` row that has anything to do with skills, as text."""
    rows = store._conn.execute(
        "SELECT key, value FROM settings WHERE key LIKE '%skills%' ORDER BY key"
    ).fetchall()
    return {row["key"]: row["value"] for row in rows}


def main() -> int:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        # The import-time store points at the production database; redirect it to a
        # copy so importing the router cannot touch real rows.
        copy = Path(tmp) / "monitor_tasks.db"
        shutil.copyfile(ROOT / "monitor_tasks.db", copy)
        dao.base.TASK_DB_PATH = copy

        import importlib

        agent_api = importlib.import_module("routes.agent_api")
        state_module = importlib.import_module("commons.state")

        app = FastAPI()
        app.include_router(agent_api.router)
        client = TestClient(app)

        saved_env = os.environ.pop("SKILLS_ROOT", None)
        cases: list[dict[str, Any]] = []
        try:
            with client:
                for index, case in enumerate(CASES):
                    store = fresh_store(Path(tmp) / f"case{index}.db")
                    state_module.monitor_store = store
                    if case.get("legacy"):
                        store._set_setting("skills_root", case["legacy"])
                    response = client.put("/api/admin/skills-roots", json=case["body"])
                    entry: dict[str, Any] = {
                        "label": case["label"],
                        "request": case["body"],
                        "legacy": case.get("legacy"),
                        "status": response.status_code,
                    }
                    if response.status_code == 200:
                        entry["ok"] = True
                        entry["response"] = response.json()
                        # What the next start reads back: the row, through the reader.
                        stored = store.get_skills_roots()
                        entry["reloaded"] = (
                            None
                            if stored is None
                            else [
                                {"path": root.path, "is_default": root.is_default}
                                for root in stored
                            ]
                        )
                    else:
                        entry["ok"] = False
                        entry["detail"] = detail_of(response)
                        entry["fields"] = fields_of(response)
                    entry["settings"] = skill_rows(store)
                    cases.append(entry)
                    store.close()
        finally:
            if saved_env is not None:
                os.environ["SKILLS_ROOT"] = saved_env

        payload = {"cases": cases}
        out = ROOT / "rust" / "dao-rs" / "fixtures" / "skills_roots_write.json"
        out.write_text(json.dumps(payload, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
        print(f"wrote {out} ({len(cases)} cases)")
        return 0


if __name__ == "__main__":
    raise SystemExit(main())
