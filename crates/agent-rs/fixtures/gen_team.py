"""Capture the ``team_*`` contract, protocol and runtime behavior from Python.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_team.py

Every expected value comes from the source's own modules: the four tool
handlers and the real ``ToolRegistry``, the pure rules in ``team_protocol``, the
teammate registry builder, and the runtime scenarios in ``team_scenarios.py``
(real ``TeamHub``, ``Mailbox``, ``TeammateRuntime`` threads and a scripted
model). Only the temporary root, random ``req_`` ids and real paths are
normalized.
"""

from __future__ import annotations

import copy
import json
import os
import re
import shutil
import sys
import tempfile
from pathlib import Path
from typing import Any, Callable, Dict, List, Optional

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
sys.path.insert(0, str(HERE))
os.chdir(PYROOT)

from agent.agent_loop.team import (  # noqa: E402
    DEFAULT_CLOSE_SECONDS,
    TEAMMATE_EXCLUDED_TOOLS,
    make_team_hub,
)
from agent.agent_loop.team import hub as hub_module  # noqa: E402
from agent.agent_loop.team import teammate as teammate_module  # noqa: E402
from agent.agent_loop.team.teammate import (  # noqa: E402
    DEFAULT_TEAMMATE_MAX_STEPS,
    IDLE_POLL_SECONDS,
    MAX_RESUMES_PER_TASK,
    build_system_prompt,
)
from agent.models import ToolOutcome  # noqa: E402
from agent.tool_registry import ToolRegistry  # noqa: E402
from agent.tools.task_store import MemoryBoardStore, TaskBoard  # noqa: E402
from agent.tools.team_port import OFFLINE_TEXT  # noqa: E402
from agent.tools.team_protocol import (  # noqa: E402
    LEAD,
    MAX_MESSAGE_CHARS,
    MAX_PROMPT_CHARS,
    MAX_ROLE_CHARS,
    MAX_ROSTER_ITEMS,
    MAX_WAIT_SECONDS,
    RESERVED_NAMES,
    STATUSES,
    TeamError,
    format_events,
    make_message,
    render_roster,
    validate_content,
    validate_name,
    validate_prompt,
    validate_role,
    validate_wait_seconds,
)

from team_scenarios import TOOLS, normalize_root, run_scenarios  # noqa: E402


def outcome_of(call: Callable[[], Any]) -> Dict[str, Any]:
    try:
        value = call()
    except Exception as exc:  # noqa: BLE001 - the exception is the fixture
        return {
            "error": str(exc),
            "type": type(exc).__name__,
            "reason": getattr(exc, "reason", None),
        }
    if isinstance(value, ToolOutcome):
        return {
            "value": {
                "model_text": value.model_text,
                "details": value.details,
            }
        }
    return {"value": value}


class FakeTeam:
    """The same in-memory ``TeamPort`` the source tool contract tests use."""

    def __init__(
        self,
        roster_items: Optional[List[Dict[str, Any]]] = None,
        events: Optional[List[Dict[str, Any]]] = None,
    ) -> None:
        self.calls: List[Any] = []
        self.roster_items = list(roster_items or [])
        self.events = list(events or [])

    def spawn(self, *, name, role, prompt, task_id="") -> str:
        self.calls.append(["spawn", name, role, prompt, task_id])
        assigned = f" for task {task_id}" if task_id else ""
        return (
            f"Teammate '{name}' started as {role}{assigned}. It runs in the background; "
            "call team_status with wait_seconds to collect what it reports."
        )

    def send(self, *, sender, to, content) -> str:
        self.calls.append(["send", sender, to, content])
        return f"Sent to {to}"

    def roster(self):
        self.calls.append(["roster"])
        return copy.deepcopy(self.roster_items)

    def drain(self, timeout=0.0):
        self.calls.append(["drain", timeout])
        events, self.events = self.events, []
        return copy.deepcopy(events)

    def shutdown(self, *, name) -> str:
        self.calls.append(["shutdown", name])
        return f"Shutdown requested from {name}"


def tool_case(
    name: str,
    tool: str,
    arguments: Dict[str, Any],
    *,
    team: bool = True,
    sender: str = "lead",
    roster: Optional[List[Dict[str, Any]]] = None,
    events: Optional[List[Dict[str, Any]]] = None,
) -> Dict[str, Any]:
    fake = FakeTeam(roster, events) if team else None
    registry = ToolRegistry(
        enabled_tools=[tool],
        team=fake,
        team_sender=sender,
    )
    result = outcome_of(lambda: registry.execute_tool(tool, arguments))
    return {
        "name": name,
        "tool": tool,
        "arguments": arguments,
        "team": team,
        "sender": sender,
        "roster": copy.deepcopy(roster or []),
        "events": copy.deepcopy(events or []),
        "result": result,
        "calls": fake.calls if fake is not None else [],
    }


def tool_cases() -> List[Dict[str, Any]]:
    cases = [
        tool_case(
            "spawn_valid",
            "team_spawn",
            {"name": " auth ", "role": " refactor ", "prompt": " do it ", "task_id": " task_1 "},
        ),
        tool_case("spawn_no_task", "team_spawn", {"name": "auth", "role": "r", "prompt": "p"}),
        tool_case(
            "spawn_numeric_task",
            "team_spawn",
            {"name": "auth", "role": "r", "prompt": "p", "task_id": 123},
        ),
        tool_case(
            "spawn_false_task",
            "team_spawn",
            {"name": "auth", "role": "r", "prompt": "p", "task_id": False},
        ),
        tool_case("spawn_blank_name", "team_spawn", {"name": "", "role": "r", "prompt": "p"}),
        tool_case("spawn_reserved_name", "team_spawn", {"name": "lead", "role": "r", "prompt": "p"}),
        tool_case("spawn_bad_name", "team_spawn", {"name": "has space", "role": "r", "prompt": "p"}),
        tool_case("spawn_blank_role", "team_spawn", {"name": "auth", "role": "", "prompt": "p"}),
        tool_case("spawn_blank_prompt", "team_spawn", {"name": "auth", "role": "r", "prompt": "  "}),
        tool_case(
            "spawn_long_role",
            "team_spawn",
            {"name": "auth", "role": "r" * (MAX_ROLE_CHARS + 1), "prompt": "p"},
        ),
        tool_case(
            "spawn_long_prompt",
            "team_spawn",
            {"name": "auth", "role": "r", "prompt": "p" * (MAX_PROMPT_CHARS + 1)},
        ),
        tool_case(
            "spawn_unexpected_keyword",
            "team_spawn",
            {"name": "auth", "role": "r", "prompt": "p", "extra": 1},
        ),
        tool_case("spawn_missing", "team_spawn", {}),
        tool_case("spawn_offline", "team_spawn", {"name": "auth", "role": "r", "prompt": "p"}, team=False),
        tool_case("send_valid", "team_send", {"to": " auth ", "content": " keep API "}),
        tool_case("send_teammate_sender", "team_send", {"to": "lead", "content": "hi"}, sender="bob"),
        tool_case("send_empty", "team_send", {"to": "auth", "content": "   "}),
        tool_case(
            "send_long",
            "team_send",
            {"to": "auth", "content": "x" * (MAX_MESSAGE_CHARS + 1)},
        ),
        tool_case("send_unexpected", "team_send", {"to": "auth", "content": "hi", "extra": 1}),
        tool_case("send_offline", "team_send", {"to": "auth", "content": "hi"}, team=False),
        tool_case("status_empty", "team_status", {}),
        tool_case(
            "status_roster_and_events",
            "team_status",
            {"wait_seconds": 12},
            roster=[
                {
                    "name": "auth",
                    "role": "refactor auth",
                    "status": "working",
                    "task_id": "task_1",
                    "shutdown_request": "",
                },
                {
                    "name": "tests",
                    "role": "test writer",
                    "status": "idle",
                    "task_id": "",
                    "shutdown_request": "req_123456",
                },
            ],
            events=[
                {
                    "from": "tests",
                    "to": "lead",
                    "type": "result",
                    "content": "Tests pass.",
                    "metadata": {},
                },
                {
                    "from": "bob",
                    "to": "lead",
                    "type": "shutdown_response",
                    "content": "Shutdown acknowledged.",
                    "metadata": {"request_id": "req_123456"},
                },
            ],
        ),
        tool_case("status_wait_clamped", "team_status", {"wait_seconds": 10000}),
        tool_case("status_wait_negative", "team_status", {"wait_seconds": -5}),
        tool_case("status_wait_string", "team_status", {"wait_seconds": " 12.5 "}),
        tool_case("status_wait_invalid", "team_status", {"wait_seconds": "soon"}),
        tool_case("status_wait_list", "team_status", {"wait_seconds": [1]}),
        tool_case("status_wait_empty_list", "team_status", {"wait_seconds": []}),
        tool_case("status_wait_true", "team_status", {"wait_seconds": True}),
        tool_case("status_unexpected", "team_status", {"extra": 1}),
        tool_case("status_offline", "team_status", {}, team=False),
        tool_case("shutdown_valid", "team_shutdown", {"name": " auth "}),
        tool_case("shutdown_blank", "team_shutdown", {"name": "  "}),
        tool_case("shutdown_reserved", "team_shutdown", {"name": "lead"}),
        tool_case("shutdown_unexpected", "team_shutdown", {"name": "auth", "extra": 1}),
        tool_case("shutdown_offline", "team_shutdown", {"name": "auth"}, team=False),
    ]
    return cases


def protocol_cases() -> Dict[str, Any]:
    def values(fn: Callable[[Any], Any], inputs: List[Any]) -> List[Dict[str, Any]]:
        return [{"input": value, "outcome": outcome_of(lambda value=value: fn(value))} for value in inputs]

    names = [
        "valid",
        "a",
        "A1_-",
        " lead ",
        "Lead",
        "user",
        "system",
        "agent",
        "",
        "   ",
        None,
        False,
        0,
        123,
        "has space",
        "-leading-dash",
        "a" * 64,
        "a" * 65,
        "é",
        ["x"],
    ]
    roles = ["", "  x  ", "r" * MAX_ROLE_CHARS, "r" * (MAX_ROLE_CHARS + 1), None, 5]
    prompts = ["", " x ", "p" * MAX_PROMPT_CHARS, "p" * (MAX_PROMPT_CHARS + 1), None]
    contents = ["", " c ", "x" * MAX_MESSAGE_CHARS, "x" * (MAX_MESSAGE_CHARS + 1), None]
    waits = [0, -1, 12, 10000, "12", " 1.5 ", "", "soon", None, False, True, [], [1], {}, {"a": 1}]
    messages = [
        make_message(
            sender="tests",
            to="lead",
            content="Tests pass.",
            msg_type="result",
        ),
        make_message(
            sender="bob",
            to="lead",
            content="Shutdown acknowledged.",
            msg_type="shutdown_response",
            metadata={"request_id": "req_123456"},
        ),
    ]
    message_meta = [
        {
            "sender": "lead",
            "to": "bob",
            "content": "hello",
            "msg_type": "message",
            "metadata": {},
        }
    ]
    long_message = make_message(sender="lead", to="bob", content="x" * (MAX_MESSAGE_CHARS + 5))
    roster_items = [
        {
            "name": "auth",
            "role": "refactor auth",
            "status": "working",
            "task_id": "task_1",
            "shutdown_request": "",
        },
        {
            "name": "tests",
            "role": "  test writer  ",
            "status": "idle",
            "task_id": "",
            "shutdown_request": "req_123456",
        },
    ]
    many_roster = [
        {
            "name": f"t{index}",
            "role": "",
            "status": "idle",
            "task_id": "",
            "shutdown_request": "",
        }
        for index in range(MAX_ROSTER_ITEMS + 2)
    ]
    return {
        "constants": {
            "lead": LEAD,
            "reserved_names": sorted(RESERVED_NAMES),
            "statuses": list(STATUSES),
            "max_role_chars": MAX_ROLE_CHARS,
            "max_prompt_chars": MAX_PROMPT_CHARS,
            "max_message_chars": MAX_MESSAGE_CHARS,
            "max_roster_items": MAX_ROSTER_ITEMS,
            "max_wait_seconds": MAX_WAIT_SECONDS,
            "offline_text": OFFLINE_TEXT,
            "excluded_tools": sorted(TEAMMATE_EXCLUDED_TOOLS),
        },
        "names": values(validate_name, names),
        "roles": values(validate_role, roles),
        "prompts": values(validate_prompt, prompts),
        "contents": values(validate_content, contents),
        "waits": values(validate_wait_seconds, waits),
        "messages": [
            {"arguments": item, "value": make_message(**item)} for item in message_meta
        ]
        + [{"length": len(long_message["content"]), "value": long_message}],
        "format_events": [
            {"messages": [], "text": format_events([])},
            {"messages": messages, "text": format_events(messages)},
            {"messages": [{}], "text": format_events([{}])},
        ],
        "render_roster": [
            {"roster": [], "text": render_roster([])},
            {"roster": roster_items, "text": render_roster(roster_items)},
            {"roster": many_roster, "text": render_roster(many_roster)},
        ],
    }


def registry_cases(root: Path) -> Dict[str, Any]:
    board = TaskBoard(MemoryBoardStore(), "session:session-1", "session-1")
    registry = ToolRegistry(
        enabled_tools=list(TOOLS),
        base_dir=str(root),
        session_id="session-1",
        task_id="task-1",
        task_board=board,
    )
    events: List[Any] = []
    hub = make_team_hub(
        registry=registry,
        provider=object(),
        emitter=__import__(
            "agent.agent_loop.events", fromlist=["EventEmitter"]
        ).EventEmitter(lambda task_id, event: events.append(event), "task-1"),
    )
    child = hub_module._build_teammate_registry(registry, "bob", hub)
    return {
        "parent_tools": list(registry.tools.keys()),
        "child_tools": list(child.tools.keys()),
        "sorted_child_tools": sorted(child.tools.keys()),
        "excluded_tools": sorted(TEAMMATE_EXCLUDED_TOOLS),
        "team_sender": child.team_sender,
        "claimant": child.task_board.claimant,
        "same_board_store": child.task_board.store is board.store,
        "own_todo_board": child.todo_board is not registry.todo_board,
        "ask_broker_none": child.user_question_broker is None,
        "team_is_hub": child.team is hub,
    }


def main() -> None:
    root = Path(tempfile.mkdtemp(prefix="team-fixture-"))
    try:
        data = {
            "_source": (
                "agent/tools/team_*.py + agent/agent_loop/team/*.py + "
                "agent/agent_loop/team_context.py"
            ),
            "limits": {
                "default_close_seconds": DEFAULT_CLOSE_SECONDS,
                "event_text_limit": hub_module.EVENT_TEXT_LIMIT,
                "drain_poll_seconds": hub_module.DRAIN_POLL_SECONDS,
                "default_teammate_max_steps": DEFAULT_TEAMMATE_MAX_STEPS,
                "idle_poll_seconds": IDLE_POLL_SECONDS,
                "max_resumes_per_task": MAX_RESUMES_PER_TASK,
                "excluded_tools": sorted(TEAMMATE_EXCLUDED_TOOLS),
            },
            "system_prompt": normalize_root(
                build_system_prompt("bob", "reader", str(root)), root
            ),
            "messages": {
                "teammate_ack": "Shutdown acknowledged.",
                "shutdown_request": "Finish the current step and shut down.",
                "idle": "Waiting for more work.",
                "no_report": "(no report)",
            },
            "protocol": protocol_cases(),
            "tool_cases": tool_cases(),
            "registry": registry_cases(root),
            "scenarios": run_scenarios(),
        }
    finally:
        shutil.rmtree(root, ignore_errors=True)
    text = json.dumps(data, ensure_ascii=False, indent=1)
    (HERE / "team.json").write_text(text, encoding="utf-8")
    print("wrote team.json", len(text), "bytes")


if __name__ == "__main__":
    main()
