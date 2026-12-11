"""Dump the tool catalog the tools page reads, straight from the real registry.

`agent/tools/catalog.py` builds these specs in code — there is no table — so the
only honest fixture is what the registry itself produces. `GET /api/tools` answers
`describe_tools()` joined with `list_agents()`; this records that join: who may
call each tool, its permission gate, category, implementing file and parameter
count.

The description is the `zh-CN` translation where one exists and the English
source otherwise, which is the rule the admin follows per tool (`toolMeta.js`,
`localizedText`) — not a half-translated mix.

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
    translation = (item.get("description_i18n") or {}).get(LOCALE) or {}
    properties = (item.get("parameters") or {}).get("properties") or {}
    return {
        "name": item["name"],
        "description": translation.get("description") or item["description"],
        "permission": item["permission"],
        "scopes": list(item["scopes"]),
        "category": item["category"],
        "has_preview": item["has_preview"],
        "source": item["source"],
        "parameter_count": len(properties),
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
        "_source": "agent.tools.registry ToolRegistry.describe_tools + _agent_uses, zh-CN text",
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
