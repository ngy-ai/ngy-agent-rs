"""Dump the scheduled-task page's reads, from a database the real DAO built.

`monitor_tasks.db` carries no schedules today, so a fixture read from it would be
an empty list — which proves nothing about the queries. This script therefore
builds a **fresh** database with the real schema (`_SqliteTaskStore`), writes the
rows through the real write methods (`create_schedule`, `update_schedule`,
`claim_schedule_fire`, `create_schedule_run`), and then reads them back through
the real read methods. Both sides of the fixture come from Python; the Rust port
has to answer the same questions against the same rows.

The rows travel as SQL, not as JSON: `iterdump()` output is replayed into an
in-memory database on the Rust side, so the port queries real tables instead of a
hand-assembled mock. What the entities look like is recorded beside it, which is
what makes the `or ""` / `bool()` coercions comparable at all.

The cron half is separate: `next_fire_after` / `cron_matches` / `validate_cron` are
pure functions of the expression and a moment, and the table lists both, so the
port is judged against the Python search rather than against arithmetic done twice.

Run from the repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_schedules.py
"""

from __future__ import annotations

import importlib
import json
import sys
import tempfile
from datetime import datetime
from pathlib import Path

# Taken from the working directory, not from this file: the file lives under a
# junction (`<repo>/rust` -> the Rust repo), so resolving it walks out of the
# repository entirely.
ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

import dao.base  # noqa: E402
from dao.scheduled import ScheduleCreate, ScheduleRunCreate, ScheduleUpdate  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

cron_module = importlib.import_module("agent.runtime.scheduling.cron")

# Moments the cron table is evaluated at. Fixed values, not `now`: the point is a
# comparison that does not move between the dump and the test.
CRON_MOMENTS = (
    "2026-12-11T08:30:00",
    "2026-12-13T23:59:00",  # a Sunday, just before midnight
    "2026-02-28T23:59:00",
    "2026-01-01T00:00:00",
    "2027-12-31T23:59:00",
    "2028-02-29T00:00:00",  # leap day, which `0 0 29 2 *` must find
)

CRON_EXPRESSIONS = (
    "* * * * *",
    "0 9 * * *",
    "*/15 * * * *",
    "30 9 * * 1-5",
    "0 0 1 * *",
    "0 0 1 * 1",
    "0 9 31 2 *",
    "0 */6 * * *",
    "5,35 8-10 * * 0,7",
    "0 0 * * 7",
    "15 3 1,15 * *",
    "0 22 * * 5-7",
    "0 0 29 2 *",
    "10-20/5 7 * * *",
)

# Expressions the validator should reject, and one it should accept per shape it
# accepts, so a port that only handles `*` and plain numbers is caught.
BAD_EXPRESSIONS = (
    "0 9 * *",
    "0 9 * * * *",
    "60 9 * * *",
    "0 24 * * *",
    "0 9 0 * *",
    "0 9 * 13 *",
    "0 9 * * 8",
    "*/0 * * * *",
    "0 9 1-5/x * *",
    "0 9 x * *",
    "0 9 5-3 * *",
    "0 9 1,,2 * *",
    "0 9 1- * *",
)
GOOD_EXPRESSIONS = (
    "0 9 * * *",
    "*/5 * * * *",
    "10-20/5 7 * * *",
    "0 9 1,15 * *",
    "0 9 1-5 * *",
    "0 0 * * 7",
)


def plain(entity: dict) -> dict:
    """Entity dump with datetimes kept in the text form the database stores.

    `model_dump(mode="json")` would turn `+00:00` into `Z`; the port carries the
    stored string, so the comparison has to as well.
    """
    out: dict[str, object] = {}
    for key, value in entity.items():
        out[key] = value.isoformat() if isinstance(value, datetime) else value
    return out


def seed(store: _SqliteTaskStore) -> None:  # type: ignore[name-defined]
    """Write the rows through the real methods, including the awkward combinations."""
    now = "2026-12-11T02:00:00+00:00"
    for task_id, status, query in (
        ("task-running-0001", "running", "整理昨天的 issue 并生成周报"),
        ("task-success-0002", "success", "把 src 下的 TODO 汇总成清单"),
    ):
        store._conn.execute(
            """
            INSERT INTO tasks (task_id, query, name, provider, status, created_at,
                               updated_at, session_id, model_id, agent_id)
            VALUES (?, ?, '', 'openai', ?, ?, ?, 'session-0001', NULL, 'build')
            """,
            (task_id, query, status, now, now),
        )
    store._conn.commit()

    daily = store.create_schedule(
        ScheduleCreate(
            cron="0 9 * * *",
            prompt="每天九点汇总一次昨天的变更",
            name="每日变更汇总",
            permission_mode="auto_approve",
        )
    )
    store.create_schedule(
        ScheduleCreate(
            cron="*/15 * * * 1-5",
            prompt="工作时间每 15 分钟检查一次队列",
            name="",
            agent_id="explore",
        )
    )
    paused = store.create_schedule(
        ScheduleCreate(cron="0 22 * * *", prompt="夜间清理临时文件", name="夜间清理")
    )
    store.update_schedule(paused.schedule_id, ScheduleUpdate(enabled=False))
    store.create_schedule(
        ScheduleCreate(
            cron="30 8 1 * *",
            prompt="每月一号生成账单",
            name="月度账单",
            recurring=False,
            model_id="gpt-5.1",
            workspace_id="workspace-0001",
        )
    )
    fired = store.create_schedule(
        ScheduleCreate(cron="0 9 31 2 *", prompt="永远不会到期的那条", name="无解表达式")
    )
    # A schedule that already fired: the marker is what "last fired" is read from,
    # and it is written by the same conditional UPDATE the scheduler uses.
    store.claim_schedule_fire(fired.schedule_id, "2026-12-11T09:00")

    store.create_schedule_run(
        ScheduleRunCreate(
            schedule_id=daily.schedule_id,
            trigger="cron",
            session_id="session-0001",
            task_id="task-running-0001",
        )
    )
    store.create_schedule_run(
        ScheduleRunCreate(
            schedule_id=daily.schedule_id,
            trigger="manual",
            session_id="session-0001",
            task_id="task-success-0002",
        )
    )
    store.create_schedule_run(
        ScheduleRunCreate(
            schedule_id=daily.schedule_id,
            trigger="cron",
            session_id="",
            task_id="task-deleted-0003",
            status="failed",
            error="模型 provider 不可用",
        )
    )
    store.create_schedule_run(
        ScheduleRunCreate(
            schedule_id=daily.schedule_id,
            trigger="cron",
            status="skipped",
            error="上一个任务还在跑",
        )
    )


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "schedules.db"
        store = _SqliteTaskStore(path)
        try:
            seed(store)
            schedules = store.list_schedules()
            runs_by_schedule = {
                schedule.schedule_id: store.list_schedule_runs(schedule.schedule_id, 50)
                for schedule in schedules
            }
            runs_limit_one = {
                schedule.schedule_id: store.list_schedule_runs(schedule.schedule_id, 1)
                for schedule in schedules
            }
            running = store.list_running_schedule_runs()
            active = {
                schedule.schedule_id: store.has_active_schedule_run(schedule.schedule_id)
                for schedule in schedules
            }
            dump = list(store._conn.iterdump())
        finally:
            store.close()

    next_fires = []
    for expression in CRON_EXPRESSIONS:
        for after in CRON_MOMENTS:
            moment = datetime.fromisoformat(after)
            fire = cron_module.next_fire_after(expression, moment)
            next_fires.append(
                {
                    "expression": expression,
                    "after": after,
                    "matches": cron_module.cron_matches(expression, moment),
                    "next": None if fire is None else fire.isoformat(),
                }
            )

    validation = [
        {"expression": expression, "error": cron_module.validate_cron(expression)}
        for expression in BAD_EXPRESSIONS + GOOD_EXPRESSIONS
    ]

    payload = {
        "_source": (
            "dao/scheduled.py rows written and read by the real DAO, replayed as "
            "SQL; next_fire_after/cron_matches/validate_cron from "
            "agent/runtime/scheduling/cron.py"
        ),
        "dump_sql": "\n".join(dump),
        "schedules": [plain(schedule.model_dump()) for schedule in schedules],
        "runs_by_schedule": {
            schedule_id: [plain(run.model_dump()) for run in runs]
            for schedule_id, runs in runs_by_schedule.items()
        },
        "runs_limit_one": {
            schedule_id: [plain(run.model_dump()) for run in runs]
            for schedule_id, runs in runs_limit_one.items()
        },
        "running": [plain(run.model_dump()) for run in running],
        "active": active,
        "cron": {"next_fires": next_fires, "validation": validation},
    }
    out = Path(__file__).resolve().parent / "schedules.json"
    out.write_text(json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8")
    print(
        f"wrote {out.name}: {len(schedules)} schedules, "
        f"{sum(len(runs) for runs in runs_by_schedule.values())} runs, "
        f"{len(next_fires)} cron answers, {len(validation)} validation cases"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
