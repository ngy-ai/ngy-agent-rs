"""Capture the live-update bus and status-flip contract from the real Python source.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_live.py

`commons.live_updates.UpdateHub` is the transport; `commons.state.record_task_event`
and `publish_task_status` decide what gets published when a task writes an event or
changes status (ADR 0036 / ADR 0037). Every expected frame below comes from running
those functions against a real temporary `_SqliteTaskStore`, with the two hubs
swapped for recorders. Event ids, timestamps and task ids are normalized to
``<id>`` / ``<ts>`` / ``<task>`` so the Rust replay can compare whole frames.
"""

from __future__ import annotations

import asyncio
import json
import os
import sys
import tempfile
from pathlib import Path
from typing import Any, Dict, List

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.models import EventCategory, TaskEvent, TaskStatus  # noqa: E402
from commons import app_events, state, task_stream  # noqa: E402
from commons.live_updates import UpdateHub  # noqa: E402
from dao import _SqliteTaskStore  # noqa: E402
from dao.sessions import SessionCreate  # noqa: E402
from dao.tasks import TaskCreate, TaskUpdate  # noqa: E402


class Recorder:
    """Stands in for an UpdateHub: records ``(topic, message)`` without a loop."""

    def __init__(self) -> None:
        self.frames: List[Dict[str, Any]] = []

    def publish(self, topic: str, message: Dict[str, Any]) -> None:
        self.frames.append({"topic": topic, "message": message})

    def for_topic(self, topic: str) -> List[Dict[str, Any]]:
        return [frame["message"] for frame in self.frames if frame["topic"] == topic]


def normalize_frame(frame: Dict[str, Any]) -> Dict[str, Any]:
    if frame.get("type") != "event":
        return frame
    event = dict(frame["event"])
    event["event_id"] = "<id>"
    event["task_id"] = "<task>"
    event["timestamp"] = "<ts>"
    return {"type": "event", "event": event}


def fresh_task(store: _SqliteTaskStore, status: str | None) -> str | None:
    session = store.create_session(SessionCreate(name="live"))
    task = store.create_task(
        TaskCreate(query="do something", provider="openai", session_id=session.session_id)
    )
    if status is None:
        store.delete_task(task.task_id)
        return None
    if status != TaskStatus.RUNNING.value:
        store.update_task(task.task_id, TaskUpdate(status=TaskStatus(status)))
    return task.task_id


def record_case(store: _SqliteTaskStore, name: str, initial: str | None, category: str) -> Dict[str, Any]:
    task_id = fresh_task(store, initial)
    task_hub = Recorder()
    app_hub = Recorder()
    state.task_stream.hub = task_hub
    app_events.hub = app_hub
    event = TaskEvent(
        task_id=task_id or "missing-task",
        category=EventCategory(category),
        title="Sample event",
        data={"ok": True},
    )
    state.record_task_event(event)
    after = store.get_task_status(task_id) if task_id else None
    stored = False
    if task_id:
        stored = any(item.event_id == event.event_id for item in store.get_events(task_id))
    return {
        "name": name,
        "initial_status": initial,
        "category": category,
        "after_status": after,
        "stored": stored,
        "task_frames": [
            normalize_frame(frame) for frame in task_hub.for_topic(task_id or "missing-task")
        ],
        "app_frames": app_hub.for_topic(app_events.TOPIC),
    }


def status_case(store: _SqliteTaskStore, status: str | None) -> Dict[str, Any]:
    task_id = fresh_task(store, status)
    task_hub = Recorder()
    app_hub = Recorder()
    state.task_stream.hub = task_hub
    app_events.hub = app_hub
    state.publish_task_status(task_id or "missing-task")
    return {
        "status": status,
        "task_frames": [
            normalize_frame(frame) for frame in task_hub.for_topic(task_id or "missing-task")
        ],
        "app_frames": app_hub.for_topic(app_events.TOPIC),
    }


def hub_cases() -> Dict[str, Any]:
    async def run() -> Dict[str, Any]:
        hub = UpdateHub()
        hub.publish("t", {"type": "dropped"})
        before = hub.subscriber_count("t")
        first = hub.subscribe("t")
        second = hub.subscribe("t")
        other = hub.subscribe("other")
        hub.publish("t", {"type": "event", "n": 1})
        hub.publish("other", {"type": "event", "n": 2})
        await asyncio.sleep(0)
        got_first = [first.get_nowait(), first.get_nowait() if not first.empty() else None]
        got_second = [second.get_nowait(), second.get_nowait() if not second.empty() else None]
        got_other = [other.get_nowait(), other.get_nowait() if not other.empty() else None]
        during = hub.subscriber_count("t")
        hub.unsubscribe("t", first)
        hub.unsubscribe("t", second)
        after = hub.subscriber_count("t")
        hub.publish("t", {"type": "after"})
        return {
            "before": before,
            "during": during,
            "after": after,
            "first": got_first,
            "second": got_second,
            "other": got_other,
        }

    return asyncio.run(run())


def main() -> None:
    temp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
    store = _SqliteTaskStore(Path(temp.name) / "tasks.db")
    previous_store = state.monitor_store
    original_task_hub = task_stream.hub
    original_app_hub = app_events.hub
    state.monitor_store = store
    try:
        status_for_event = []
        for category in EventCategory:
            status = state.status_for_event(category)
            status_for_event.append(
                {"category": category.value, "status": status.value if status else None}
            )

        publish_cases = [
            status_case(store, status)
            for status in (
                TaskStatus.RUNNING.value,
                TaskStatus.WAITING.value,
                TaskStatus.SUCCESS.value,
                TaskStatus.FAILED.value,
                TaskStatus.STOPPED.value,
                TaskStatus.REVERTED.value,
                None,
            )
        ]

        record_cases = [
            record_case(store, "permission_request_running_to_waiting", "running", "permission_request"),
            record_case(store, "permission_request_already_waiting", "waiting", "permission_request"),
            record_case(store, "permission_decision_waiting_to_running", "waiting", "permission_decision"),
            record_case(store, "permission_decision_running", "running", "permission_decision"),
            record_case(store, "user_question_running_to_waiting", "running", "user_question"),
            record_case(store, "user_answer_waiting_to_running", "waiting", "user_answer"),
            record_case(store, "settled_task_keeps_status", "success", "permission_request"),
            record_case(store, "stopped_task_keeps_status", "stopped", "permission_request"),
            record_case(store, "debug_event_leaves_status", "running", "debug"),
            record_case(store, "missing_task_drops_event", None, "permission_request"),
        ]

        data = {
            "_source": (
                "commons/state.py::status_for_event/record_task_event/publish_task_status, "
                "commons/live_updates.py::UpdateHub, commons/app_events.py"
            ),
            "status_for_event": status_for_event,
            "in_flight_statuses": sorted(state._IN_FLIGHT_STATUSES),
            "publish_task_status": publish_cases,
            "record_task_event": record_cases,
            "hub": hub_cases(),
        }
        out = HERE / "live.json"
        out.write_text(json.dumps(data, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
        print(f"wrote {out.name} {out.stat().st_size} bytes")
    finally:
        state.monitor_store = previous_store
        task_stream.hub = original_task_hub
        app_events.hub = original_app_hub
        store.close()
        temp.cleanup()


if __name__ == "__main__":
    main()
