r"""Capture the Python executor's observable answers as fixtures for agent-rs.

Run from the Python repository root (or anywhere; it chdirs there)::

    E:\projects\ngy-py-agent\.venv\Scripts\python.exe gen_executor.py

Outputs (next to this file):
  wire.json     parse/fallback/title/streaming fold outputs
  prompts.json  mode/agent prompts + AGENTS.md instruction formatting
  launch.json   launch_task validation ladder and resolved run fields
  history.json  build_session_history over seeded event logs
  loop.json     run_react_loop events/answers with scripted providers

Timing fields that depend on the wall clock are normalised to placeholders in loop
fixtures; prompt fixtures use a fixed non-existent workspace path so the working
directory block is identical on both sides.
"""

from __future__ import annotations

import json
import os
import sqlite3
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.agent_loop import messages as msg_mod  # noqa: E402
from agent.agent_loop.tool_titles import tool_title  # noqa: E402
from agent.streaming import StreamAccumulator, StreamDelta  # noqa: E402
from agent import agents_md, modes  # noqa: E402
from agent.agents_md import AgentsMdSettings  # noqa: E402
from agent.history import build_session_history  # noqa: E402


def write_json(name: str, payload) -> None:
    (HERE / name).write_text(
        json.dumps(payload, ensure_ascii=False, indent=1, default=str), encoding="utf-8"
    )
    print("wrote", name, len(json.dumps(payload)))


# --------------------------------------------------------------------------- wire


def gen_wire() -> None:
    parse_cases = [
        {
            "message": {
                "role": "assistant",
                "content": "hi",
                "tool_calls": [
                    {
                        "id": "call-1",
                        "type": "function",
                        "function": {"name": "read_file", "arguments": '{"file_path": "a.txt"}'},
                    },
                    {"id": "call-2", "function": {"name": "glob", "arguments": "not json"}},
                    {"id": "call-3", "function": {"name": "grep", "arguments": {"pattern": "x"}}},
                    {"id": "call-4", "function": {"name": "", "arguments": "{}"}},
                    {"id": "call-5"},
                ],
            }
        },
        {"message": {"role": "assistant", "content": "just text"}},
    ]
    parsed_cases = []
    for case in parse_cases:
        calls = msg_mod._parse_tool_calls(case["message"])
        parsed_cases.append(
            {
                "message": case["message"],
                "calls": [[name, args, call_id] for name, args, call_id in calls],
            }
        )

    fallback_cases = [
        {"content": '  {"name": "read_file", "arguments": {"file_path": "x"}}  '},
        {"content": '{"name": "read_file"}'},
        {"content": '{"name": "", "arguments": {}}'},
        {"content": '{"name": "x", "arguments": [1]}'},
        {"content": "not json"},
        {"content": "[1, 2]"},
    ]
    fallback = []
    for case in fallback_cases:
        parsed = msg_mod._tool_fallback_parse(case["content"])
        fallback.append(
            {
                "content": case["content"],
                "parsed": None if parsed is None else [parsed[0], parsed[1]],
            }
        )

    titles = []
    for name, arguments in [
        ("read_file", {"file_path": "src/main.rs"}),
        ("exec_command", {"command": "echo   hello", "description": "打印问候"}),
        ("exec_command", {"command": "a" * 80}),
        ("glob", {"pattern": "**/*.py", "path": "."}),
        ("todo_write", {"todos": [{"content": "x", "status": "pending"}]}),
        ("mystery", {"a": 1, "b": [1, 2]}),
        ("nothing", {}),
        ("write_file", {"file_a": True, "tags": ["x"], "content": "line1\nline2"}),
    ]:
        titles.append({"name": name, "arguments": arguments, "title": tool_title(name, arguments)})

    stream_cases = []
    delta_sets = [
        [
            {"reasoning": "I should read the file. "},
            {"reasoning": "Then answer."},
            {"content": "Reading."},
            {"tool_calls": [{"index": 0, "id": "call-1", "name": "read_file", "arguments": ""}]},
            {"tool_calls": [{"index": 0, "arguments": '{"path": "a.txt"}'}]},
            {"finish_reason": "tool_calls"},
            {"usage": {"prompt_tokens": 11, "completion_tokens": 7, "total_tokens": 18}},
        ],
        [
            {"content": "done"},
            {"finish_reason": "stop"},
            {"usage": {"prompt_tokens": 3, "completion_tokens": 2}},
        ],
    ]
    for index, raw_deltas in enumerate(delta_sets):
        ticks = iter([100.0, 100.1, 100.25, 100.6])
        clock = lambda: next(ticks, 100.6)  # noqa: E731
        accumulator = StreamAccumulator(clock=clock)
        for raw in raw_deltas:
            accumulator.feed(StreamDelta(**raw))
        completion = accumulator.result()
        stream_cases.append(
            {
                "deltas": raw_deltas,
                "message": completion.message,
                "finish_reason": completion.finish_reason,
                "usage": completion.usage,
                "chunk_count": completion.chunk_count,
                "first_token_ms": completion.first_token_ms,
                "duration_ms": completion.duration_ms,
                "raw_response": completion.raw_response("fake-model", ""),
            }
        )

    history_in = [
        {"role": "system", "content": "sys"},
        {"role": "user", "content": "new"},
    ]
    history_prev = [
        {"role": "user", "content": "old"},
        {"role": "assistant", "content": "old answer"},
    ]
    merged = msg_mod._with_history(history_in, history_prev)
    merged_no_system = msg_mod._with_history([{"role": "user", "content": "q"}], history_prev)

    base_dir_cases = [
        {
            "prompt": "P",
            "base_dir": "E:/ws/project",
            "result": msg_mod._with_base_dir("P", "E:/ws/project"),
        },
        {
            "prompt": "P",
            "base_dir": "   ",
            "result": None,  # filled below with cwd-normalised text
        },
    ]
    no_dir = msg_mod._with_base_dir("P", None)
    base_dir_cases[1]["result"] = no_dir
    default_root = str((Path.cwd() / "data" / "default_workspace").resolve()).replace("\\", "/")
    base_dir_cases[1]["default_root"] = default_root

    write_json(
        "wire.json",
        {
            "parse_cases": parsed_cases,
            "fallback": fallback,
            "titles": titles,
            "stream": stream_cases,
            "with_history": {"system": merged, "no_system": merged_no_system},
            "with_base_dir": base_dir_cases,
        },
    )


# ------------------------------------------------------------------------ prompts


def gen_prompts() -> None:
    mode_prompts = []
    for mode in ("build", "ask", "plan"):
        for enable_tools in (True, False):
            mode_prompts.append(
                {
                    "agent_id": mode,
                    "enable_tools": enable_tools,
                    "prompt": modes.build_system_prompt(mode, enable_tools),
                }
            )
    agent_prompts = []
    agents = [
        {"id": "preset-a", "system_prompt": "You are Preset A.", "skill_names": ["step_by_step", "cite_sources"], "tool_names": None},
        {"id": "preset-empty", "system_prompt": "No skills.", "skill_names": [], "tool_names": ["read_file"]},
        {"id": "preset-unknown-skill", "system_prompt": "Skill?", "skill_names": ["nope", "self_reflect"], "tool_names": []},
    ]
    for raw in agents:
        agent = SimpleNamespace(**raw)
        for enable_tools in (True, False):
            agent_prompts.append(
                {
                    "agent": raw,
                    "enable_tools": enable_tools,
                    "prompt": modes.build_system_prompt_from_agent(agent, enable_tools),
                }
            )

    tmp = Path(tempfile.mkdtemp())
    ws = tmp / "ws"
    ws.mkdir()
    (ws / "AGENTS.md").write_text("\ufeff# Root Rules\r\n\r\nUse tabs.\r\n", encoding="utf-8")
    (ws / "sub").mkdir()
    (ws / "sub" / "AGENTS.md").write_text("Sub rules", encoding="utf-8")
    (ws / "sub" / "deep").mkdir()
    (ws / "sub" / "deep" / "AGENT.md").write_text("Deep legacy", encoding="utf-8")
    (ws / "node_modules").mkdir()
    (ws / "node_modules" / "AGENTS.md").write_text("skip me", encoding="utf-8")
    (ws / ".hidden").mkdir()
    (ws / ".hidden" / "AGENTS.md").write_text("skip hidden", encoding="utf-8")
    instructions = agents_md.load_instructions(str(ws), AgentsMdSettings(enabled=True, max_bytes=32768))
    agents_md_fixture = {
        "root_content": (ws / "AGENTS.md").read_text(encoding="utf-8"),
        "root_text": "Sub rules",
        "deep_text": "Deep legacy",
        "format": agents_md.format_instructions(instructions),
        "appended": agents_md.append_project_instructions("BASE", instructions),
    }
    disabled = agents_md.load_instructions(str(ws), AgentsMdSettings(enabled=False, max_bytes=32768))
    agents_md_fixture["disabled"] = disabled

    write_json(
        "prompts.json",
        {
            "mode_prompts": mode_prompts,
            "agent_prompts": agent_prompts,
            "agents_md": agents_md_fixture,
        },
    )


# ------------------------------------------------------------------------- launch


def gen_launch() -> None:
    from agent.runtime import launcher
    from agent.runtime.config import build_provider_config
    from commons import state
    from dao import _SqliteTaskStore
    from dao.llm import ModelCreate, ProviderCreate
    from dao.sessions import SessionCreate, WorkspaceCreate
    from dao.tasks import TaskCreate, TaskEvent, TaskFinish
    from commons.limits import MAX_MESSAGE_CHARS

    tmp = Path(tempfile.mkdtemp())
    db_path = tmp / "world.db"
    store = _SqliteTaskStore(db_path)
    provider = store.llm.create_provider(
        ProviderCreate(name="local", protocol="openai-compatible", base_url="http://127.0.0.1:9/v1", api_key="sk-test")
    )
    provider_b = store.llm.create_provider(
        ProviderCreate(name="cloud", protocol="anthropic", base_url="https://example.test", api_key="sk-b")
    )
    model_a = store.llm.create_model(
        ModelCreate(name="Model A", provider_id=provider.provider_id, max_input_tokens=16000, supports_image_input=True, thinking_mode=True, max_output_tokens=2048, supports_tool_calls=True)
    )
    model_b = store.llm.create_model(ModelCreate(name="Model B", provider_id=provider_b.provider_id))
    model_orphan = store.llm.create_model(ModelCreate(name="Orphan", provider_id="gone-provider"))
    model_blank = store.llm.create_model(ModelCreate(name="Blank", provider_id="   "))
    workspace = store.create_workspace(WorkspaceCreate(name="WS", root_path="E:/ws/demo"))
    session_ws = store.create_session(SessionCreate(name="With WS", workspace_id=workspace.workspace_id))
    session_plain = store.create_session(SessionCreate(name="Plain"))
    from dao.todos import SessionTodoCreate
    store.set_session_todos(
        SessionTodoCreate(session_id=session_ws.session_id, task_id="seed-task", todos=[{"content": "seed step", "status": "pending"}])
    )

    # Archived finished turn so history is non-empty for session_ws.
    old = store.create_task(
        TaskCreate(
            query="old question", provider="openai-compatible", session_id=session_ws.session_id,
            model_id=model_a.model_id, agent_id="build",
        )
    )
    store.finish_task(old.task_id, TaskFinish(success=True, result="old answer"))

    store.set_agent_max_steps(12)
    store.set_agents_md_config(enabled=False, max_bytes=4096)
    store.set_permission_mode("deny_all")

    state.monitor_store = store
    state.agent_max_steps = 12
    state.agents_md_enabled = False
    state.agents_md_max_bytes = 4096
    from agent.tools.permissions import PermissionMode
    state.permission_mode = PermissionMode.DENY_ALL

    dump = "\n".join(sqlite3.connect(db_path).iterdump())
    ids = {
        "provider_a": provider.provider_id,
        "provider_b": provider_b.provider_id,
        "model_a": model_a.model_id,
        "model_b": model_b.model_id,
        "model_orphan": model_orphan.model_id,
        "model_blank": model_blank.model_id,
        "session_ws": session_ws.session_id,
        "session_plain": session_plain.session_id,
    }

    cases = []
    base = {"query": "do something", "session_id": ids["session_ws"], "model_id": ids["model_a"], "agent_id": "build"}
    raw_cases = [
        ("too_long_query", {**base, "query": "x" * (MAX_MESSAGE_CHARS + 1)}),
        ("blank_agent", {**base, "agent_id": "   "}),
        ("unknown_agent", {**base, "agent_id": "no-such-agent"}),
        ("blank_model", {**base, "model_id": "   "}),
        ("unknown_model", {**base, "model_id": "no-such-model"}),
        ("model_no_provider", {**base, "model_id": ids["model_orphan"]}),
        ("provider_missing", {**base, "model_id": ids["model_orphan"]}),
        ("blank_session", {**base, "session_id": ""}),
        ("unknown_session", {**base, "session_id": "gone"}),
        (
            "ok_defaults",
            {**base, "query": "first real question", "model_id": ids["model_a"], "permission_mode": None},
        ),
        ("ok_override_auto", {**base, "model_id": ids["model_a"], "permission_mode": "auto_approve"}),
        ("ok_override_ask", {**base, "model_id": ids["model_a"], "permission_mode": "ask"}),
        ("ok_plain_session", {**base, "session_id": ids["session_plain"], "model_id": ids["model_b"]}),
    ]
    # "model_blank" has a blank provider; drop the duplicate probe unless it differs.
    raw_cases = [c for c in raw_cases if c[0] != "provider_missing"]

    with mock_patch(launcher, "TaskRunner") as runner_cls:
        for name, raw in raw_cases:
            case_db = tmp / f"{name}.db"
            conn = sqlite3.connect(case_db)
            conn.executescript(dump)
            conn.commit()
            conn.close()
            case_store = _SqliteTaskStore(case_db)
            state.monitor_store = case_store
            state.permission_mode = PermissionMode.DENY_ALL
            state.agent_max_steps = 12
            state.agents_md_enabled = False
            state.agents_md_max_bytes = 4096
            before = len(case_store.list_tasks())
            runner_cls.reset_mock()
            try:
                launched = launcher.launch_task(
                    query=raw["query"],
                    session_id=raw["session_id"],
                    model_id=raw["model_id"],
                    agent_id=raw["agent_id"],
                    permission_mode=raw.get("permission_mode"),
                )
                expect = {
                    "ok": True,
                    "status": launched.status,
                    "agent_id": launched.agent_id,
                    "task_count": len(case_store.list_tasks()) - before,
                }
                kwargs = runner_cls.call_args.kwargs
                task_run = kwargs["task"]
                resolved = kwargs["resolved"]
                config = build_provider_config(resolved.model, resolved.provider)
                expect["prepared"] = {
                    "query": task_run.query,
                    "model_id": task_run.model_id,
                    "session_id": task_run.session_id,
                    "max_steps": task_run.max_steps,
                    "agent_id": task_run.agent_id,
                    "permission_mode": str(task_run.permission_mode),
                    "provider_protocol": resolved.provider.protocol,
                    "config": {
                        "provider_protocol": config.provider_protocol,
                        "model": config.model,
                        "api_key": config.api_key,
                        "base_url": config.base_url,
                        "max_input_tokens": config.max_input_tokens,
                        "supports_image_input": config.supports_image_input,
                    },
                    "base_dir": resolved.base_dir,
                    "history_messages": len(kwargs["history_messages"] or []),
                }
            except launcher.TaskLaunchError as exc:
                expect = {
                    "ok": False,
                    "status_code": exc.status_code,
                    "detail": exc.detail,
                    "task_count": len(case_store.list_tasks()) - before,
                }
            case_store.close()
            cases.append({"name": name, "input": raw, "expect": expect})

    write_json("launch.json", {"ids": ids, "dump_sql": dump, "cases": cases})


class mock_patch:
    """Tiny stand-in for unittest.mock.patch.object so we avoid importing mock here."""

    def __class_getitem__(cls, item):
        return cls

    def __init__(self, target, name):
        from unittest import mock
        self._patch = mock.patch.object(target, name)

    def __enter__(self):
        return self._patch.__enter__()

    def __exit__(self, *exc):
        return self._patch.__exit__(*exc)


# ------------------------------------------------------------------------ history


def gen_history() -> None:
    from commons import state
    from dao import _SqliteTaskStore
    from dao.sessions import SessionCreate
    from dao.tasks import TaskCreate, TaskEvent, TaskFinish

    tmp = Path(tempfile.mkdtemp())
    store = _SqliteTaskStore(tmp / "history.db")
    session = store.create_session(SessionCreate(name="History"))
    sid = session.session_id

    def add_task(query, result, status_ok, events):
        task = store.create_task(
            TaskCreate(query=query, provider="openai", session_id=sid, model_id=None, agent_id="build")
        )
        for index, (category, title, data) in enumerate(events):
            store.append_event(task.task_id, TaskEvent(task_id=task.task_id, category=category, title=title, data=data))
        store.finish_task(task.task_id, TaskFinish(success=status_ok, result=result, status=None if status_ok else "failed"))
        return task.task_id

    t1 = add_task(
        "first question",
        "first answer",
        True,
        [
            (
                "llm_response",
                "Step 1",
                {
                    "step": 1,
                    "raw_response": {
                        "choices": [
                            {
                                "message": {
                                    "role": "assistant",
                                    "content": "Reading.",
                                    "reasoning_content": "hidden",
                                    "tool_calls": [
                                        {
                                            "id": "call-1",
                                            "type": "function",
                                            "function": {"name": "read_file", "arguments": '{"file_path": "a.txt"}'},
                                        }
                                    ],
                                }
                            }
                        ]
                    },
                },
            ),
            ("tool_result", "read_file : a.txt", {"step": 1, "name": "read_file", "tool_call_id": "call-1", "result": "file body", "is_error": False}),
            (
                "llm_response",
                "Step 2",
                {"step": 2, "raw_response": {"choices": [{"message": {"role": "assistant", "content": "partial"}}]}},
            ),
        ],
    )
    add_task("failed question", "ignored", False, [])
    add_task(
        "second question",
        "second answer",
        True,
        [
            (
                "llm_response",
                "Step 1",
                {
                    "step": 1,
                    "raw_response": {
                        "choices": [
                            {
                                "message": {
                                    "role": "assistant",
                                    "content": "",
                                    "tool_calls": [
                                        {
                                            "id": "call-x",
                                            "type": "function",
                                            "function": {"name": "glob", "arguments": '{"pattern": "*"}'},
                                        }
                                    ],
                                }
                            }
                        ]
                    },
                },
            )
        ],
    )
    t4 = add_task("third question", "third answer", True, [])
    # A very long turn to exercise clipping + budget: 30 messages of steps.
    long_events = []
    long_payload = "x" * 9000
    for step in range(1, 8):
        long_events.append(
            (
                "llm_response",
                f"Step {step}",
                {
                    "step": step,
                    "raw_response": {
                        "choices": [
                            {
                                "message": {
                                    "role": "assistant",
                                    "content": f"step {step} " + ("y" * 9000),
                                    "tool_calls": [
                                        {
                                            "id": f"c{step}",
                                            "type": "function",
                                            "function": {"name": "read_file", "arguments": "{}"},
                                        }
                                    ],
                                }
                            }
                        ]
                    },
                },
            )
        )
        long_events.append(
            ("tool_result", "read_file", {"step": step, "name": "read_file", "tool_call_id": f"c{step}", "result": long_payload, "is_error": False})
        )
    add_task("long question " + ("q" * 9000), "long answer", True, long_events)

    state.monitor_store = store
    full = build_session_history(sid)
    budgeted = build_session_history(sid, max_messages=4, max_chars=50000)
    tight = build_session_history(sid, max_messages=60, max_chars=900)
    dump = "\n".join(sqlite3.connect(tmp / "history.db").iterdump())
    write_json(
        "history.json",
        {
            "session_id": sid,
            "dump_sql": dump,
            "full": full,
            "budgeted": budgeted,
            "tight": tight,
        },
    )
    store.close()


# --------------------------------------------------------------------------- loop


def gen_loop() -> None:
    from unittest.mock import patch
    from commons import state
    from dao import _SqliteTaskStore
    from agent.agent_loop import run_react_loop

    state.monitor_store = _SqliteTaskStore(Path(tempfile.mkdtemp()) / "loop.db")

    class Registry:
        base_dir = "E:/ws/loop-demo"
        read_only_roots = ()
        permission_broker = None
        user_question_broker = None

        def __init__(self, results):
            self.executed = []
            self._results = results

        def get_tool_schemas(self, provider):
            return []

        def execute_tool(self, name, arguments):
            self.executed.append([name, arguments])
            return self._results.get(name, {"error": f"Tool '{name}' not found"})

    class Provider:
        wire_compatible_with_openai = True

        def __init__(self, script, supports_streaming=True):
            self.config = SimpleNamespace(provider_protocol="openai", model="fake-model")
            self.supports_streaming = supports_streaming
            self._script = script
            self.requests = []

        def build_request_payload(self, messages, tools=None, **kwargs):
            self.requests.append([dict(message) for message in messages])
            return {"messages": messages, "tools": tools or []}

        def chat_completion(self, messages, tools=None, **kwargs):
            if self.supports_streaming:
                raise AssertionError("one-shot call on a streaming provider")
            message, finish_reason, usage = self._script[0]
            self._script = self._script[1:]
            return SimpleNamespace(
                choices=[SimpleNamespace(message=SimpleNamespace(**message), finish_reason=finish_reason)],
                usage=usage,
            )

        def stream_chat_completion(self, messages, tools=None, **kwargs):
            deltas, self._script = self._script[0], self._script[1:]
            for raw in deltas:
                yield StreamDelta(**raw)

    def scripted_stream(turns):
        return [
            [
                *(
                    [{"reasoning": "think"}] if "reasoning" not in turn else [{"reasoning": turn["reasoning"]}]
                ),
                *([{"content": turn["content"]}] if turn.get("content") else []),
                *(
                    [
                        {"tool_calls": [{"index": 0, "id": turn["call_id"], "name": turn["name"], "arguments": ""}]},
                        {"tool_calls": [{"index": 0, "arguments": json.dumps(turn["arguments"])}]},
                    ]
                    if turn.get("name")
                    else []
                ),
                {"finish_reason": "tool_calls" if turn.get("name") else "stop"},
            ]
            for turn in turns
        ]

    def run_case(name, provider, *, stream=True, max_steps=4, stop_after=None, registry_results=None, query="read a.txt"):
        registry = Registry(registry_results or {"read_file": "file body"})
        events = []
        calls = {"n": 0}

        def should_stop():
            calls["n"] += 1
            return stop_after is not None and calls["n"] > stop_after

        with patch(
            "agent.agent_loop.loop._build_runtime",
            return_value=("openai", registry, provider, []),
        ):
            result = run_react_loop(
                user_query=query,
                task_id="task-fixture",
                max_steps=max_steps,
                verbose=False,
                stream=stream,
                base_dir="E:/ws/loop-demo",
                agent_id="build",
                enable_tools=True,
                should_stop=should_stop if stop_after is not None else None,
                event_sink=lambda task_id, event: events.append(event),
            )
        return {
            "name": name,
            "result": result,
            "executed": registry.executed,
            "requests": provider.requests,
            "events": [
                {
                    "category": str(event.category.value if hasattr(event.category, "value") else event.category),
                    "title": event.title,
                    "collapsed": event.collapsed,
                    "data": normalize_event_data(event.data),
                }
                for event in events
            ],
        }

    def normalize_event_data(data):
        if isinstance(data, dict):
            out = {}
            for key, value in data.items():
                if key in ("first_token_ms", "duration_ms"):
                    out[key] = "<timing>"
                else:
                    out[key] = normalize_event_data(value)
            return out
        if isinstance(data, list):
            return [normalize_event_data(item) for item in data]
        return data

    streaming = Provider(
        scripted_stream(
            [
                {"reasoning": "I should read the file. ", "content": "Reading.", "call_id": "call-1", "name": "read_file", "arguments": {"file_path": "a.txt"}},
                {"reasoning": "The file is short.", "content": "done"},
            ]
        )
    )
    one_shot = Provider(
        [
            (
                {"role": "assistant", "content": "one shot", "reasoning_content": "quiet thinking"},
                "stop",
                SimpleNamespace(prompt_tokens=3, completion_tokens=2, total_tokens=5),
            )
        ],
        supports_streaming=False,
    )
    step_limit = Provider(
        scripted_stream(
            [
                {"content": "", "call_id": "c1", "name": "read_file", "arguments": {"file_path": "a.txt"}},
                {"content": "", "call_id": "c2", "name": "read_file", "arguments": {"file_path": "a.txt"}},
            ]
        )
    )
    stopped = Provider(
        scripted_stream(
            [
                {"content": "", "call_id": "c1", "name": "read_file", "arguments": {"file_path": "a.txt"}},
                {"content": "never reached"},
            ]
        )
    )
    unknown_tool = Provider(
        scripted_stream(
            [
                {"content": "", "call_id": "c1", "name": "mystery", "arguments": {}},
                {"content": "ok"},
            ]
        )
    )
    fallback = Provider(
        scripted_stream(
            [
                {"content": json.dumps({"name": "read_file", "arguments": {"file_path": "f.txt"}})},
                {"content": "fallback done"},
            ]
        )
    )

    cases = [
        run_case("streaming_two_steps", streaming),
        run_case("one_shot", one_shot, stream=False),
        run_case("step_limit", step_limit, max_steps=2),
        run_case("stopped_mid_tools", stopped, stop_after=2),
        run_case("unknown_tool", unknown_tool, registry_results={}),
        run_case("fallback_parse", fallback),
    ]
    write_json("loop.json", {"cases": cases})


if __name__ == "__main__":
    gen_wire()
    gen_prompts()
    gen_launch()
    gen_history()
    gen_loop()
