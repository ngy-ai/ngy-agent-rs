"""Dump the OpenAI function schemas of the implemented tools.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_tool_schemas.py

`tool_schemas.json` is the fixture `ToolRegistry::new` reads. The source registry
is the only authority for descriptions and parameter shapes: hand-editing this
file would let the model-facing contract drift from `agent/tools/*/spec.py`.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.registry import ToolRegistry  # noqa: E402

IMPLEMENTED = [
    "todo_write",
    "memory_search",
    "memory_save",
    "task_create",
    "task_update",
    "task_list",
    "task_get",
    "task_claim",
    "task_complete",
    "subagent",
    "workflow",
    "team_spawn",
    "team_send",
    "team_status",
    "team_shutdown",
    "code_interpreter",
    "glob",
    "grep",
    "web_search",
    "web_fetch",
    "web_browser",
    "vault_http",
    "read_file",
    "edit_file",
    "write_file",
    "delete_file",
    "exec_command",
    "write_stdin",
    "computer_observe",
    "computer_control",
    "ask_user_question",
    "skill_create",
]


def main() -> None:
    registry = ToolRegistry(enabled_tools=IMPLEMENTED)
    schemas = {
        item["function"]["name"]: item
        for item in registry.get_tool_schemas("openai")
    }
    text = json.dumps(schemas, ensure_ascii=False, indent=1)
    (HERE / "tool_schemas.json").write_text(text, encoding="utf-8")
    print("wrote tool_schemas.json", len(schemas), "tools")


if __name__ == "__main__":
    main()
