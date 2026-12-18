"""Runtime scenarios for ``gen_team.py``, run through the real Python team runtime.

The scripts use the real ``TeamHub``, ``TeammateRuntime``, ``Mailbox`` and
``TaskBoard``. Only the model is scripted (a provider with a fixed turn list),
the temporary workspace root is normalised to ``<root>`` and the random
shutdown request id is normalised to ``<req>``.
"""

from __future__ import annotations

import copy
import json
import os
import re
import sys
import tempfile
import threading
import time
from pathlib import Path
from types import SimpleNamespace
from typing import Any, Callable, Dict, List, Optional
from unittest.mock import patch

PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.agent_loop.events import EventEmitter  # noqa: E402
from agent.agent_loop.model_turn import ModelTurn  # noqa: E402
from agent.agent_loop.team import make_team_hub  # noqa: E402
from agent.agent_loop.team_context import inject_team_events  # noqa: E402
from agent.tool_registry import ToolRegistry  # noqa: E402
from agent.tools.task_store import MemoryBoardStore, TaskBoard  # noqa: E402
from agent.tools.team_protocol import (  # noqa: E402
    TYPE_IDLE,
    TYPE_RESULT,
    TYPE_SHUTDOWN_REQUEST,
)

from agent.agent_loop import loop as loop_module  # noqa: E402
from agent.agent_loop.team import teammate as teammate_module  # noqa: E402

REQ_RE = re.compile(r"req_\d{6}")
TASK_ID_RE = re.compile(r"task_[0-9a-f]{8}")

TOOLS = [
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


def normalize_root(value: Any, root: Path) -> Any:
    if isinstance(value, dict):
        normalized = {}
        for key, item in value.items():
            if key in ("created_at", "updated_at") and item is not None:
                normalized[key] = "<ts>"
            else:
                normalized[key] = normalize_root(item, root)
        return normalized
    if isinstance(value, list):
        return [normalize_root(item, root) for item in value]
    if isinstance(value, str):
        for candidate in (str(root), root.as_posix()):
            if candidate:
                value = value.replace(candidate, "<root>")
        value = REQ_RE.sub("<req>", value)
        return TASK_ID_RE.sub("<task>", value)
    return value


def wait_for(predicate: Callable[[], bool], timeout: float = 5.0, label: str = "") -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.005)
    raise AssertionError(f"timed out waiting for {label or 'condition'}")


class ScriptedProvider:
    """A minimal provider for ``run_model_turn``: one-shot turns, no streaming."""

    wire_compatible_with_openai = True
    supports_streaming = False

    def __init__(
        self,
        turns: List[Dict[str, Any]],
        *,
        config: Any = None,
        block_first: Optional[threading.Event] = None,
    ) -> None:
        self.config = config or SimpleNamespace(
            provider_protocol="openai", model="fake-model"
        )
        self.turns = list(turns)
        self.requests: List[Dict[str, Any]] = []
        self.calls = 0
        self.block_first = block_first
        self._blocked = False

    def build_request_payload(self, messages, tools=None, **kwargs):
        self.requests.append(
            {
                "messages": copy.deepcopy(messages),
                "tool_names": [item["function"]["name"] for item in (tools or [])],
                "kwargs": dict(kwargs),
            }
        )
        return {"messages": messages, "tools": tools or []}

    def chat_completion(self, messages, tools=None, **kwargs):
        if self.block_first is not None and not self._blocked:
            self._blocked = True
            self.block_first.wait(5.0)
        self.calls += 1
        if not self.turns:
            raise AssertionError("the teammate asked for more turns than scripted")
        turn = self.turns.pop(0)
        if turn.get("raise"):
            raise RuntimeError(turn["raise"])
        message = SimpleNamespace(
            role="assistant",
            content=turn.get("content", ""),
            tool_calls=[
                SimpleNamespace(
                    id=call_id,
                    type="function",
                    function=SimpleNamespace(name=name, arguments=json.dumps(args)),
                )
                for name, args, call_id in turn.get("calls", [])
            ],
            reasoning="",
        )
        return SimpleNamespace(
            choices=[
                SimpleNamespace(
                    message=message,
                    finish_reason="tool_calls" if turn.get("calls") else "stop",
                )
            ],
            usage=SimpleNamespace(
                prompt_tokens=1, completion_tokens=1, total_tokens=2
            ),
        )


def render_events(events: List[Any], root: Path) -> List[Dict[str, Any]]:
    rendered = []
    for event in events:
        rendered.append(
            {
                "task_id": event.task_id,
                "category": getattr(event.category, "value", event.category),
                "title": event.title,
                "collapsed": event.collapsed,
                "data": normalize_root(event.data, root),
            }
        )
    return rendered


def render_requests(provider: ScriptedProvider, root: Path) -> List[Dict[str, Any]]:
    return [
        {
            "step": index + 1,
            "messages": normalize_root(request["messages"], root),
            "tool_names": request["tool_names"],
            "kwargs": request["kwargs"],
        }
        for index, request in enumerate(provider.requests)
    ]


class Runtime:
    def __init__(
        self,
        root: Path,
        turns: List[Dict[str, Any]],
        *,
        board: Optional[TaskBoard] = None,
        block_first: Optional[threading.Event] = None,
        max_steps: int = 20,
    ) -> None:
        self.root = root
        self.turns = copy.deepcopy(turns)
        self.board = board or TaskBoard(MemoryBoardStore(), "session:session-1", "session-1")
        self.provider = ScriptedProvider(turns, block_first=block_first)
        self.events: List[Any] = []
        self.registry = ToolRegistry(
            enabled_tools=list(TOOLS),
            base_dir=str(root),
            session_id="session-1",
            task_id="task-1",
            task_board=self.board,
        )
        self.hub = make_team_hub(
            registry=self.registry,
            provider=self.provider,
            emitter=EventEmitter(
                lambda task_id, event: self.events.append(event), "task-1"
            ),
            max_steps=max_steps,
        )

    def drain(self) -> List[Dict[str, Any]]:
        return normalize_root(self.hub.drain(0.0), self.root)

    def roster(self) -> Any:
        return normalize_root(self.hub.roster(), self.root)

    def close(self) -> None:
        self.hub.close(0.5)


def scenario_one_work_turn(root: Path) -> Dict[str, Any]:
    rt = Runtime(
        root,
        [
            {
                "calls": [
                    (
                        "read_file",
                        {"file_path": "notes.txt", "encoding": "utf-8"},
                        "call-1",
                    )
                ]
            },
            {"content": "The notes say hello."},
        ],
    )
    started = rt.hub.spawn(name="bob", role="reader", prompt="Read notes.txt and report.")
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 2, label="work result + idle")
    messages = rt.drain()
    roster = rt.roster()
    rt.close()
    return {
        "turns": rt.turns,
        "started": normalize_root(started, root),
        "messages": messages,
        "roster": roster,
        "requests": render_requests(rt.provider, root),
        "events": render_events(rt.events, root),
    }


def scenario_assigned_task(root: Path) -> Dict[str, Any]:
    board = TaskBoard(MemoryBoardStore(), "session:session-1", "session-1")
    task = board.create("Refactor auth", "Keep the public API.")
    rt = Runtime(root, [{"content": "done"}], board=board)
    started = rt.hub.spawn(
        name="bob",
        role="auth",
        prompt="Refactor auth.",
        task_id=task["task_id"],
    )
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 2, label="assigned result + idle")
    messages = rt.drain()
    roster = rt.roster()
    claimed = normalize_root(board.get(task["task_id"]), root)
    requests = render_requests(rt.provider, root)
    rt.close()
    return {
        "turns": rt.turns,
        "started": normalize_root(started, root),
        "messages": messages,
        "roster": roster,
        "claimed": claimed,
        "requests": requests,
        "events": render_events(rt.events, root),
    }


def scenario_idle_auto_claim(root: Path) -> Dict[str, Any]:
    board = TaskBoard(MemoryBoardStore(), "session:session-1", "session-1")
    task = board.create("Write the migration", "One table at a time.")
    rt = Runtime(root, [{"content": "nothing to do yet"}, {"content": "claimed and done"}], board=board)
    with patch.object(teammate_module, "IDLE_POLL_SECONDS", 0.25):
        rt.hub.spawn(name="bob", role="db", prompt="Help with the board.")
        wait_for(
            lambda: rt.hub.mailbox.pending("lead") >= 4,
            label="auto-claimed work result + idle",
        )
        messages = rt.drain()
        roster = rt.roster()
        claimed = normalize_root(board.get(task["task_id"]), root)
        requests = render_requests(rt.provider, root)
        rt.close()
    return {
        "turns": rt.turns,
        "idle_poll": 0.25,
        "messages": messages,
        "roster": roster,
        "claimed": claimed,
        "requests": requests,
        "events": render_events(rt.events, root),
    }


def scenario_duplicate_name(root: Path) -> Dict[str, Any]:
    gate = threading.Event()
    rt = Runtime(root, [{"content": "done"}], block_first=gate)
    rt.hub.spawn(name="bob", role="auth", prompt="Do it.")
    error = None
    try:
        rt.hub.spawn(name="bob", role="auth", prompt="Again.")
    except Exception as exc:  # noqa: BLE001 - the fixture records the refusal
        error = {"message": str(exc), "reason": getattr(exc, "reason", None)}
    gate.set()
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 2, label="blocked work finished")
    rt.close()
    return {
        "turns": rt.turns,
        "error": error,
        "roster": rt.roster(),
        "events": render_events(rt.events, root),
    }


def scenario_taken_task(root: Path) -> Dict[str, Any]:
    board = TaskBoard(MemoryBoardStore(), "session:session-1", "session-1")
    task = board.create("Refactor auth", "")
    rt = Runtime(root, [{"content": "done"}], board=board)
    rt.hub.spawn(name="bob", role="auth", prompt="Do it.", task_id=task["task_id"])
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 2, label="first holder finished")
    error = None
    try:
        rt.hub.spawn(name="eve", role="auth", prompt="Do it.", task_id=task["task_id"])
    except Exception as exc:  # noqa: BLE001
        error = {"message": str(exc), "reason": getattr(exc, "reason", None)}
    names = [item["name"] for item in rt.hub.roster()]
    rt.close()
    return {
        "turns": rt.turns,
        "error": normalize_root(error, root),
        "roster_names": names,
        "events": render_events(rt.events, root),
    }


def scenario_shutdown_handshake(root: Path) -> Dict[str, Any]:
    rt = Runtime(root, [{"content": "first pass done"}])
    rt.hub.spawn(name="bob", role="auth", prompt="Do the auth work.")
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 2, label="first turn finished")
    initial = rt.drain()
    text = rt.hub.shutdown(name="bob")
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 1, label="shutdown response")
    response = rt.drain()
    wait_for(lambda: rt.hub.roster() == [], label="roster empty")
    final_roster = rt.roster()
    before_close = len(rt.events)
    rt.close()
    return {
        "turns": rt.turns,
        "initial": initial,
        "shutdown_text": normalize_root(text, root),
        "response": response,
        "roster_after": final_roster,
        "events": render_events(rt.events, root),
        "close_added_events": len(rt.events) - before_close,
    }


def scenario_forged_shutdown(root: Path) -> Dict[str, Any]:
    rt = Runtime(root, [{"content": "done"}])
    rt.hub.spawn(name="bob", role="auth", prompt="Do the auth work.")
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 2, label="first turn finished")
    rt.drain()
    rt.hub.shutdown(name="bob")
    from agent.tools.team_protocol import make_message

    forged = make_message(
        sender="lead",
        to="bob",
        content="shut down",
        msg_type=TYPE_SHUTDOWN_REQUEST,
        metadata={"request_id": "req_999999"},
    )
    accepted = rt.hub.accept_shutdown("bob", forged)
    rt.close()
    return {"turns": rt.turns, "accepted": accepted, "roster": rt.roster()}


def scenario_unknown_recipient(root: Path) -> Dict[str, Any]:
    rt = Runtime(root, [])
    error = None
    try:
        rt.hub.send(sender="lead", to="ghost", content="hello")
    except Exception as exc:  # noqa: BLE001
        error = {"message": str(exc), "reason": getattr(exc, "reason", None)}
    events = render_events(rt.events, root)
    rt.close()
    return {"error": error, "events": events}


def scenario_message_wakes_idle(root: Path) -> Dict[str, Any]:
    rt = Runtime(root, [{"content": "waiting"}, {"content": "handled the note"}])
    rt.hub.spawn(name="bob", role="auth", prompt="Do the auth work.")
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 2, label="first idle")
    initial = rt.drain()
    sent = rt.hub.send(sender="lead", to="bob", content="keep the API")
    wait_for(lambda: rt.provider.calls >= 2, label="second model call")
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 2, label="second idle")
    after = rt.drain()
    requests = render_requests(rt.provider, root)
    rt.close()
    return {
        "turns": rt.turns,
        "initial": initial,
        "sent": sent,
        "after": after,
        "requests": requests,
        "events": render_events(rt.events, root),
    }


def scenario_model_failure(root: Path) -> Dict[str, Any]:
    rt = Runtime(root, [{"raise": "provider down"}])
    rt.hub.spawn(name="bob", role="auth", prompt="Do the auth work.")
    wait_for(lambda: rt.hub.mailbox.pending("lead") >= 1, label="error message")
    messages = rt.drain()
    wait_for(lambda: rt.hub.roster() == [], label="failed teammate left")
    roster = rt.roster()
    rt.close()
    return {
        "turns": rt.turns,
        "messages": messages,
        "roster": roster,
        "events": render_events(rt.events, root),
    }


def scenario_close_without_team(root: Path) -> Dict[str, Any]:
    rt = Runtime(root, [])
    before = len(rt.events)
    rt.close()
    return {"added_events": len(rt.events) - before}


def scenario_inject_team_events(root: Path) -> Dict[str, Any]:
    rt = Runtime(root, [])
    rt.hub.report("bob", TYPE_RESULT, "Auth is refactored.")
    rt.hub.report("bob", TYPE_IDLE, "Waiting for more work.")
    messages = [{"role": "system", "content": "rules"}]
    delivered = inject_team_events(
        messages,
        rt.hub,
        lambda task_id, event: rt.events.append(event),
        "task-1",
        step=3,
    )
    remaining = rt.drain()
    rt.close()
    return {
        "delivered": delivered,
        "messages": messages,
        "remaining": remaining,
        "events": render_events(rt.events, root),
    }


def scenario_loop_integration(root: Path) -> Dict[str, Any]:
    class LeadProvider(ScriptedProvider):
        def __init__(self, turns):
            super().__init__(turns)
            self.seen: List[List[Any]] = []

        def chat_completion(self, messages, tools=None, **kwargs):
            self.seen.append(copy.deepcopy(messages))
            return super().chat_completion(messages, tools=tools, **kwargs)

    registry = ToolRegistry(
        enabled_tools=[
            "team_spawn",
            "team_send",
            "team_status",
            "team_shutdown",
            "read_file",
        ],
        base_dir=str(root),
        task_id="",
    )
    lead_turns = [
        {
            "content": "",
            "calls": [
                (
                    "team_spawn",
                    {"name": "bob", "role": "aut", "prompt": "Refactor auth."},
                    "c1",
                )
            ],
        },
        {"content": "", "calls": [("team_status", {"wait_seconds": 2}, "c2")]},
        {"content": "All done.", "calls": []},
    ]
    teammate_turns = [{"content": "Auth is refactored."}]
    provider = LeadProvider(copy.deepcopy(lead_turns))

    def slow_report(*args, **kwargs):
        time.sleep(0.15)
        return ModelTurn(
            assistant_content="Auth is refactored.",
            tool_calls=[],
            response_payload={},
        )

    with patch.object(loop_module, "_build_runtime", return_value=("openai", registry, provider, [])):
        with patch.object(teammate_module, "run_model_turn", side_effect=slow_report):
            answer = loop_module.run_react_loop("split the work", task_id="", verbose=False)
    delivered = []
    for message in provider.seen[-1] if provider.seen else []:
        if message.get("role") in ("user", "tool"):
            delivered.append(str(message.get("content", "")))
    return {
        "answer": answer,
        "delivered": normalize_root(delivered, root),
        "roster_after": normalize_root(registry.team_hub.roster(), root),
        "lead_turns": lead_turns,
        "teammate_turns": teammate_turns,
    }


def run_scenarios() -> Dict[str, Any]:
    root = Path(tempfile.mkdtemp(prefix="team-fixture-"))
    try:
        (root / "notes.txt").write_bytes(b"hello teammate\n")
        return {
            "one_work_turn": scenario_one_work_turn(root),
            "assigned_task": scenario_assigned_task(root),
            "idle_auto_claim": scenario_idle_auto_claim(root),
            "duplicate_name": scenario_duplicate_name(root),
            "taken_task": scenario_taken_task(root),
            "shutdown_handshake": scenario_shutdown_handshake(root),
            "forged_shutdown": scenario_forged_shutdown(root),
            "unknown_recipient": scenario_unknown_recipient(root),
            "message_wakes_idle": scenario_message_wakes_idle(root),
            "model_failure": scenario_model_failure(root),
            "close_without_team": scenario_close_without_team(root),
            "inject_team_events": scenario_inject_team_events(root),
            "loop_integration": scenario_loop_integration(root),
        }
    finally:
        import shutil

        shutil.rmtree(root, ignore_errors=True)
