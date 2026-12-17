"""Capture the system-prompt memory index through the real ``PromptComposer``.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_memory_prompt.py

The composer reads a ``MemoryBook`` over ``InMemoryMemoryStore``, emits the
``Recalled memories`` debug event, and renders the index through the source's own
``append_memory_context`` / ``render_memory_index``. The default workspace path
is normalised to ``<default-workspace>`` because each checkout has its own.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path
from types import SimpleNamespace
from typing import Any, Dict, List

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.agent_loop.events import EventEmitter  # noqa: E402
from agent.agent_loop.prompt import PromptComposer  # noqa: E402
from agent.agents_md import AgentsMdSettings  # noqa: E402
from agent.tools.file_access import default_workspace_root  # noqa: E402
from agent.tools.memory_store import InMemoryMemoryStore, MemoryBook  # noqa: E402

DEFAULT_ROOT = default_workspace_root().as_posix()
QUERY = "how should I indent this?"


def book(
    records: List[Dict[str, Any]],
    *,
    max_chars: int,
    enabled: bool,
) -> MemoryBook:
    store = InMemoryMemoryStore()
    for record in records:
        store.upsert_memory(
            record["name"],
            record.get("type", "user"),
            record.get("description", ""),
            record["body"],
        )
    return MemoryBook(store, max_prompt_chars=max_chars, enabled=enabled)


def run_case(
    label: str,
    records: List[Dict[str, Any]],
    *,
    max_chars: int = 4000,
    enabled: bool = True,
    initial_messages: List[Dict[str, Any]] | None = None,
) -> Dict[str, Any]:
    memories = book(records, max_chars=max_chars, enabled=enabled)
    events: List[Dict[str, Any]] = []

    def sink(task_id: str, event: Any) -> None:
        events.append(
            {
                "category": event.category.value,
                "title": event.title,
                "data": event.data,
                "collapsed": event.collapsed,
            }
        )

    emitter = EventEmitter(sink=sink, task_id="task-memory")
    runtime = SimpleNamespace(
        mcp_status=[],
        todo_board=None,
        memory_book=memories,
    )
    spec = SimpleNamespace(
        initial_messages=(
            [dict(message) for message in initial_messages]
            if initial_messages is not None
            else None
        ),
        history_messages=None,
        append_user_query=True,
        user_query=QUERY,
        agent=None,
        enable_tools=True,
        agent_id="build",
        base_dir=None,
        agents_md_settings=AgentsMdSettings(enabled=False, max_bytes=32768),
    )
    composed = PromptComposer(spec, runtime, emitter).compose()
    messages = json.loads(
        json.dumps(composed.messages, ensure_ascii=False).replace(
            DEFAULT_ROOT, "<default-workspace>"
        )
    )
    return {
        "label": label,
        "memories": records,
        "max_chars": max_chars,
        "enabled": enabled,
        "initial_messages": initial_messages,
        "messages": messages,
        "events": events,
    }


def main() -> None:
    cases = [
        run_case(
            "index_in_prompt",
            [
                {
                    "name": "user-prefers-tabs",
                    "type": "user",
                    "description": "User prefers tabs for indentation",
                    "body": "Use tabs, not spaces, in Python files.",
                },
                {
                    "name": "project-schema",
                    "type": "project",
                    "description": "The schema is generated from Python fixtures",
                    "body": "Do not hand-edit dao-rs/src/catalog.",
                },
            ],
        ),
        run_case("empty_library", []),
        run_case(
            "disabled_library",
            [
                {
                    "name": "user-prefers-tabs",
                    "type": "user",
                    "description": "User prefers tabs for indentation",
                    "body": "Use tabs, not spaces, in Python files.",
                }
            ],
            enabled=False,
        ),
        run_case(
            "capped_index",
            [
                {
                    "name": f"note-{index}",
                    "type": "project",
                    "description": "x" * 150,
                    "body": f"body {index}",
                }
                for index in range(4)
            ],
            max_chars=260,
        ),
        run_case(
            "initial_messages_verbatim",
            [
                {
                    "name": "user-prefers-tabs",
                    "type": "user",
                    "description": "User prefers tabs for indentation",
                    "body": "Use tabs, not spaces, in Python files.",
                }
            ],
            initial_messages=[{"role": "system", "content": "custom prompt"}],
        ),
    ]
    payload = {
        "_source": "agent.agent_loop.prompt.PromptComposer with MemoryBook(InMemoryMemoryStore)",
        "query": QUERY,
        "cases": cases,
    }
    text = json.dumps(payload, ensure_ascii=False, indent=2)
    (HERE / "memory_prompt.json").write_text(text, encoding="utf-8")
    print("wrote memory_prompt.json", len(text))


if __name__ == "__main__":
    main()
