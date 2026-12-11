"""Dump what `POST /api/schedules/{id}/run` answers, case by case.

The definition write path is pinned by `gen_schedule_write.py`; the read side by
`gen_schedules.py`. What neither covers is the **manual trigger**: the route calls
`fire_schedule`, which asks "is a previous run still in flight", opens a session,
and then hands the prompt to `launch_task` — and `launch_task` has its own ladder
of existence checks (agent, model, provider) with its own wording.

The desktop window has no runner thread, so it does not fire anything. What it can
do is answer the same questions `launch_task` would, before the clock ever fires
at 09:00 unattended: *would this start, and if not, with which sentence in the run
history*. This fixture is what that answer is judged against.

Each case builds a **fresh database** with the real schema and a fixed reference
world, writes the schedule through the real `create_schedule`, and then runs the
real route coroutine. A case that reaches the launch is served by a fake
`launch_task` (the port cannot start a task thread here, and neither can this
dump): the fake records what it was called with and returns a `LaunchedTask`, so
the run row the route writes is the real one. Everything else — the skip check,
the session a failure still creates, the error sentence — is untouched Python.

Recorded per case: the pre-fire `iterdump()` so the port can replay the exact rows
and ask its own question, plus the route's answer reduced to the fields that
matter (`status`, `error`, whether a task was created, whether a session was, and
what the fake was told).

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_schedule_run.py
"""

from __future__ import annotations

import asyncio
import json
import sys
import tempfile
from datetime import UTC, datetime
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from agent.runtime import launcher  # noqa: E402
from agent.runtime.scheduling import runner  # noqa: E402
from commons import state  # noqa: E402
from dao.scheduled import ScheduleCreate, ScheduleRunCreate  # noqa: E402
from dao.sessions import SessionCreate  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402
from dao.tasks import TaskCreate  # noqa: E402
from routes import schedule_api  # noqa: E402

OUT = Path(__file__).with_name("schedule_run.json")

# The world every case shares. `model-orphan` names a provider that does not
# exist and `model-blank` names none at all: both are rows a hand edit can leave
# behind, and each has its own sentence in `launch_task`.
AGENTS = ("build", "review")
PROVIDERS = (
    ("provider-a", "Provider A", "openai"),
    ("provider-b", "Provider B", "anthropic"),
)
MODELS = (
    ("model-a", "Model A", "provider-a"),
    ("model-b", "Model B", "provider-b"),
    ("model-orphan", "Orphan", "provider-x"),
    ("model-blank", "No provider", ""),
)
WORKSPACES = (("ws-a", "Workspace A", "E:/ws/a"),)

SHORT_PROMPT = "巡检磁盘并汇报。"
TOO_LONG_PROMPT = "长" * 8001


def fresh_store(directory: Path) -> _SqliteTaskStore:
    """A new database with the real schema and the reference world above."""
    store = _SqliteTaskStore(directory / "monitor_tasks.db")
    now = datetime.now(UTC).isoformat()
    with store._lock:
        for agent_id in AGENTS:
            store._conn.execute(
                "INSERT OR REPLACE INTO agents (agent_id, name, created_at, updated_at)"
                " VALUES (?, ?, ?, ?)",
                (agent_id, agent_id.title(), now, now),
            )
        for provider_id, name, protocol in PROVIDERS:
            store._conn.execute(
                "INSERT OR REPLACE INTO providers"
                " (provider_id, name, protocol, base_url, api_key, rpm_limit, created_at, updated_at)"
                " VALUES (?, ?, ?, '', '', 0, ?, ?)",
                (provider_id, name, protocol, now, now),
            )
        for model_id, name, provider_id in MODELS:
            store._conn.execute(
                "INSERT OR REPLACE INTO models"
                " (model_id, name, provider_id, created_at, updated_at)"
                " VALUES (?, ?, ?, ?, ?)",
                (model_id, name, provider_id, now, now),
            )
        for workspace_id, name, root in WORKSPACES:
            store._conn.execute(
                "INSERT OR REPLACE INTO workspaces (workspace_id, name, root_path, created_at, updated_at)"
                " VALUES (?, ?, ?, ?, ?)",
                (workspace_id, name, root, now, now),
            )
        store._conn.commit()
    return store


def dump(store: _SqliteTaskStore) -> str:
    return "\n".join(store._conn.iterdump())


class FakeLaunch:
    """`launch_task`, recorded but not short-circuited.

    Replacing it outright would replace its checks as well — the very sentences
    this fixture is about. So the wrapper delegates to the real function and only
    notes what it was called with; the task thread is stopped one step later, by
    making `TaskRunner.start` a no-op. That keeps every check, the task row and the
    run row real, and starts nothing.
    """

    def __init__(self) -> None:
        self.calls: list[dict] = []
        self._real = runner.launch_task

    def __call__(self, **kwargs):
        self.calls.append(
            {
                key: kwargs.get(key)
                for key in ("query", "session_id", "model_id", "agent_id", "permission_mode")
            }
        )
        return self._real(**kwargs)


def count(store: _SqliteTaskStore, table: str) -> int:
    with store._lock:
        return int(store._conn.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0])


def in_flight(store: _SqliteTaskStore, schedule_id: str) -> None:
    """A previous run whose task is still going: the skip branch's precondition."""
    session = store.create_session(SessionCreate(name="Previous run"))
    task = store.create_task(
        TaskCreate(
            query=SHORT_PROMPT,
            provider="openai",
            session_id=session.session_id,
            model_id="model-a",
            agent_id="build",
        )
    )
    store.create_schedule_run(
        ScheduleRunCreate(
            schedule_id=schedule_id,
            trigger="cron",
            session_id=session.session_id,
            task_id=task.task_id,
            status="started",
        )
    )


def case(name: str, in_flight_too: bool = False, **fields) -> dict:
    with tempfile.TemporaryDirectory() as directory:
        store = fresh_store(Path(directory))
        state.monitor_store = store
        schedule = store.create_schedule(
            ScheduleCreate(cron="0 9 * * *", prompt=fields.pop("prompt", SHORT_PROMPT), **fields)
        )
        if in_flight_too:
            in_flight(store, schedule.schedule_id)
        before = (count(store, "sessions"), count(store, "schedule_runs"))
        rows = dump(store)

        fake = FakeLaunch()
        original_launch = runner.launch_task
        original_start = launcher.TaskRunner.start
        runner.launch_task = fake
        launcher.TaskRunner.start = lambda self: None
        try:
            run = asyncio.run(schedule_api.run_schedule_now(schedule.schedule_id))
        finally:
            runner.launch_task = original_launch
            launcher.TaskRunner.start = original_start
        after = (count(store, "sessions"), count(store, "schedule_runs"))
        launched = fake.calls[0] if fake.calls else None
        provider_id = None
        if launched and launched["model_id"]:
            model = store.llm.get_model(launched["model_id"])
            provider_id = model.provider_id if model is not None else None
        # Windows will not delete a file whose connection is still open, and the
        # temporary directory is what keeps these dumps from touching the real one.
        store._conn.close()

        return {
            "name": name,
            "schedule_id": schedule.schedule_id,
            "schedule": {
                "agent_id": schedule.agent_id,
                "model_id": schedule.model_id,
                "prompt_length": len(schedule.prompt),
                "permission_mode": schedule.permission_mode,
                "enabled": schedule.enabled,
            },
            "in_flight": in_flight_too,
            "dump_sql": rows,
            "outcome": {
                "status": run.status,
                "error": run.error,
                "task_created": bool(run.task_id),
                "trigger": run.trigger,
                "sessions_created": after[0] - before[0],
                "runs_created": after[1] - before[1],
                # What `launch_task` was called with, or null when it never was.
                "launched": launched,
                # The provider the model names, as the store reports it: the endpoint
                # `launch_task` would hand the runner.
                "provider_id": provider_id,
            },
        }


def generate() -> None:
    base = {"agent_id": "build", "model_id": "model-a"}
    cases = [
        case("ready", **base),
        # The route fires a paused schedule too: the pause switch is about the
        # clock, not about the button.
        case("ready-paused", enabled=False, **base),
        # "Provider default" is what both forms call an empty model id, and
        # `launch_task` refuses it outright. Every fire of such a schedule fails.
        case("model-unset", agent_id="build", model_id=None),
        case("model-unknown", agent_id="build", model_id="ghost-model"),
        case("model-without-provider", agent_id="build", model_id="model-blank"),
        case("model-provider-gone", agent_id="build", model_id="model-orphan"),
        case("agent-unknown", agent_id="ghost", model_id="model-a"),
        # A blank agent id is not "use the default" here: the route's check runs
        # before any fallback, so it is a failure like any other.
        case("agent-blank", agent_id="   ", model_id="model-a"),
        case("prompt-too-long", prompt=TOO_LONG_PROMPT, **base),
        # Two mistakes, one sentence: the prompt is checked before the agent.
        case("prompt-too-long-and-agent-unknown", prompt=TOO_LONG_PROMPT, agent_id="ghost", model_id="model-a"),
        # Same idea one rung down: the agent is checked before the model.
        case("agent-unknown-and-model-unknown", agent_id="ghost", model_id="ghost-model"),
        case("previous-run-in-flight", in_flight_too=True, **base),
    ]
    OUT.write_text(
        json.dumps({"cases": cases}, ensure_ascii=False, indent=2),
        encoding="utf-8",
    )
    print(f"wrote {OUT} ({len(cases)} cases)")
    for entry in cases:
        outcome = entry["outcome"]
        print(f"  {entry['name']:32} {outcome['status']:8} {outcome['error']}")


if __name__ == "__main__":
    generate()
