"""Dump the tool catalog the tools page reads, straight from the real registry.

`agent/tools/catalog.py` builds these specs in code — there is no table — so the
only honest fixture is what the registry itself produces. `GET /api/tools` answers
`describe_tools()` joined with `list_agents()`; this records that join: who may
call each tool, its permission gate, category, implementing file and parameter
count.

Both descriptions are recorded: the English source (`tool.description`) and the
`zh-CN` translation (`localizedText(tool, locale).description`). The admin page
searches and shows either, so a dump with only one of them cannot answer what a
keyword finds.

The parameter schema is recorded whole, for the same reason: the blacklist form
offers the argument names a tool declares (`DenyListManager.jsx`), and a name that
the schema does not declare is a rule that never matches.

Run from the repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/dump_tools.py
"""

from __future__ import annotations

import importlib
import json
import shutil
import sys
import tempfile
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

# The language the desktop app shows.
LOCALE = "zh-CN"


def described_row(item: dict, agents: list) -> dict[str, object]:
    i18n = item.get("description_i18n") or {}
    translation = i18n.get(LOCALE) or {}
    properties = (item.get("parameters") or {}).get("properties") or {}
    return {
        "name": item["name"],
        # Both languages, because the page searches both: `tool.description` is the
        # English source, `localizedText(tool, locale).description` the translation.
        # Keeping only the display copy — as this dump used to — threw away half of
        # the text a keyword can find.
        "description_en": item["description"],
        "description_zh": translation.get("description") or "",
        # The structure `localizedText` walks, cut to the one key it reads: the
        # parameter translations belong to a detail view this port does not have.
        "description_i18n": {
            locale: {"description": text["description"]}
            for locale, text in i18n.items()
            if text.get("description")
        },
        "permission": item["permission"],
        "scopes": list(item["scopes"]),
        "category": item["category"],
        "has_preview": item["has_preview"],
        "source": item["source"],
        "parameter_count": len(properties),
        # The whole schema the registry hands the route, not the slice a page reads:
        # today only `properties`' names are consumed (the blacklist form's argument
        # picker, ADR-047), but a dump is meant to answer what the route answered —
        # and the tool detail view is the next reader, not this script's business.
        "parameters": item.get("parameters") or {},
        # `_agent_uses` from `routes/tool_api.py`: `None` means every registered
        # tool, an explicit list means exactly that list (so `[]` means no tools).
        "agent_ids": [
            agent.agent_id
            for agent in agents
            if agent.tool_names is None or item["name"] in agent.tool_names
        ],
    }


def main() -> int:
    source = ROOT / "monitor_tasks.db"
    if not source.exists():
        print(f"missing database: {source}", file=sys.stderr)
        return 1

    # The store's constructor migrates whatever database it opens, so it gets a
    # copy: the production file belongs to the running server.
    with tempfile.TemporaryDirectory() as tmp:
        copy = Path(tmp) / "monitor_tasks.db"
        shutil.copyfile(source, copy)

        dao.base.TASK_DB_PATH = copy
        registry_module = importlib.import_module("agent.tools.registry")
        described = registry_module.ToolRegistry().describe_tools()

        store = _SqliteTaskStore(copy)
        try:
            agents = store.list_agents()
            rows = [described_row(item, agents) for item in described]
        finally:
            store.close()

    payload = {
        "_source": (
            "agent.tools.registry ToolRegistry.describe_tools + _agent_uses; "
            "description_en is the registry's own text, description_zh its zh-CN "
            "translation"
        ),
        "tools": rows,
    }
    out = Path(__file__).resolve().parent / "tools.json"
    out.write_text(json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8")
    print(
        f"wrote {out.name}: {len(rows)} tools, "
        f"{sum(1 for row in rows if row['agent_ids'])} usable by at least one agent"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
