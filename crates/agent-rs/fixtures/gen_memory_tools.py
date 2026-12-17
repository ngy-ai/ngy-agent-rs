"""Capture ``memory_search`` and ``memory_save`` as the Python tools answer them.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_memory_tools.py

The tools are driven through their real factories against ``MemoryBook`` with
``InMemoryMemoryStore`` - the same fallback a run without a database gets - so
every message, details object and library mutation here is the source's own
output. Dynamic ids and timestamps never enter the in-memory store, which is
why this fixture can compare byte for byte.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path
from typing import Any, Dict, List

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.memory_notes import (  # noqa: E402
    MAX_BODY_CHARS,
    MAX_DESCRIPTION_CHARS,
    MAX_MEMORIES,
)
from agent.tools.memory_save import make_memory_save_tool  # noqa: E402
from agent.tools.memory_search import make_memory_search_tool  # noqa: E402
from agent.tools.memory_store import InMemoryMemoryStore, MemoryBook  # noqa: E402

NOTE = {
    "name": "user-prefers-tabs",
    "type": "user",
    "description": "User prefers tabs for indentation",
    "body": "Use tabs, not spaces, for indentation in Python files.",
    "scope": "persistent",
}


def seed(records: List[Dict[str, Any]]) -> InMemoryMemoryStore:
    store = InMemoryMemoryStore()
    for record in records:
        store.upsert_memory(
            record["name"],
            record.get("type", "project"),
            record.get("description", ""),
            record["body"],
            record.get("source_task_id", ""),
        )
    return store


def outcome(outcome: Any) -> Dict[str, Any]:
    return {"model_text": outcome.model_text, "details": outcome.details}


def library_snapshot(store: InMemoryMemoryStore) -> Dict[str, Any]:
    records = [
        {
            "name": record["name"],
            "type": record["type"],
            "description": record["description"],
            "body": record["body"],
            "source_task_id": record.get("source_task_id", ""),
        }
        for record in store.list_memories()
    ]
    if len(records) <= 10:
        return {"items": records}
    return {"count": len(records)}


def main() -> None:
    search_cases = []

    def search_case(
        label: str,
        records: List[Dict[str, Any]],
        calls: List[Dict[str, Any]],
        *,
        enabled: bool = True,
    ) -> None:
        store = seed(records)
        tool = make_memory_search_tool(MemoryBook(store, enabled=enabled))
        answers = []
        for arguments in calls:
            answers.append({"args": arguments, **outcome(tool(**arguments))})
        search_cases.append(
            {
                "label": label,
                "enabled": enabled,
                "initial": records,
                "calls": answers,
            }
        )

    search_case("empty_library", [], [{"query": "tabs"}])
    search_case(
        "miss_names_the_library",
        [{"name": "auth-rewrite", "body": "Compliance drove the rewrite."}],
        [{"query": "indentation"}],
    )
    search_case(
        "hit_returns_description_and_body",
        [
            {
                "name": "user-prefers-tabs",
                "type": "user",
                "description": "User prefers tabs for indentation",
                "body": "Use tabs, not spaces, in Python files.",
            }
        ],
        [{"query": "indentation"}],
    )
    search_case(
        "name_hit_outranks_body_hit",
        [
            {"name": "zeta", "body": "alpha is mentioned once in this body."},
            {"name": "alpha-tabs", "body": "nothing relevant here."},
        ],
        [{"query": "alpha"}],
    )
    search_case(
        "blank_query_refused",
        [{"name": "a", "body": "b"}],
        [{"query": "  "}],
    )
    search_case(
        "limit_clamped",
        [{"name": f"note-{n}", "body": f"tab number {n}"} for n in range(12)],
        [
            {"query": "tab", "limit": 99},
            {"query": "tab", "limit": 0},
            {"query": "tab", "limit": "not a number"},
        ],
    )
    search_case(
        "budget_cap",
        [
            {"name": f"note-{n}", "body": f"tab {n} " + "tab " * 1000}
            for n in range(2)
        ],
        [{"query": "tab", "limit": 5}],
    )
    search_case(
        "disabled_library",
        [{"name": "a", "body": "b"}],
        [{"query": "tabs"}],
        enabled=False,
    )

    save_scenarios = []

    def save_scenario(
        label: str,
        records: List[Dict[str, Any]],
        calls: List[Dict[str, Any]],
        *,
        enabled: bool = True,
        task_id: str = "",
    ) -> None:
        store = seed(records)
        tool = make_memory_save_tool(
            MemoryBook(store, task_id=task_id, enabled=enabled)
        )
        answers = []
        for arguments in calls:
            answers.append({"args": arguments, **outcome(tool(**arguments))})
        save_scenarios.append(
            {
                "label": label,
                "enabled": enabled,
                "task_id": task_id,
                "initial": records,
                "calls": answers,
                "library": library_snapshot(store),
            }
        )

    save_scenario("save_new", [], [NOTE])
    save_scenario(
        "replace_same_name",
        [],
        [NOTE, {**NOTE, "body": "Tabs everywhere, including YAML."}],
    )
    save_scenario(
        "duplicate_body_other_name",
        [],
        [NOTE, {**NOTE, "name": "tabs-again"}],
    )
    save_scenario("records_task_id", [], [NOTE], task_id="task-7")
    save_scenario(
        "validation_refusals",
        [],
        [
            {**NOTE, "name": "  "},
            {**NOTE, "type": "gut-feeling"},
            {**NOTE, "description": "   "},
            {**NOTE, "description": "x" * (MAX_DESCRIPTION_CHARS + 1)},
            {**NOTE, "body": ""},
            {**NOTE, "body": "x" * (MAX_BODY_CHARS + 1)},
            {**NOTE, "scope": ""},
            {**NOTE, "scope": "forever"},
            {**NOTE, "scope": "current_task"},
            {
                **NOTE,
                "name": "no-files",
                "description": "Do not create files in this session",
                "body": "The user asked not to create files in this session.",
            },
        ],
    )
    save_scenario("disabled_save", [], [NOTE], enabled=False)
    save_scenario(
        "full_library",
        [
            {
                "name": f"note-{index:03}",
                "type": "project",
                "description": f"note {index}",
                "body": f"body {index}",
            }
            for index in range(MAX_MEMORIES)
        ],
        [{**NOTE, "name": "overflow", "body": "a new note over the ceiling"}],
    )

    payload = {
        "_source": "agent.tools.memory_search / memory_save with MemoryBook(InMemoryMemoryStore)",
        "search_cases": search_cases,
        "save_scenarios": save_scenarios,
    }
    text = json.dumps(payload, ensure_ascii=False, indent=2)
    (HERE / "memory_tools.json").write_text(text, encoding="utf-8")
    print("wrote memory_tools.json", len(text))


if __name__ == "__main__":
    main()
