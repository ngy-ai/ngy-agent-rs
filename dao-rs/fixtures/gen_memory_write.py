"""Dump what the memory **write** routes accept and reject.

The read half is pinned by `gen_memory_search.mjs` (the JS filter). This half is
about everything the routes decide on their own: the slug a name becomes,
"saving the same name replaces the note" (id and `created_at` survive), the
200-note ceiling, rename collisions, `one_line` on the description, and the three
switches written as one `settings` row.

Each case runs the **real route coroutine** against a fresh temporary database,
with `state.monitor_store` pointed at it and `state.memories_*` reset to what a
server with no row would start with. An accepted case therefore produces the row
the store really wrote; a rejected one produces the real `HTTPException` status
and detail, character for character.

Identity is recorded as booleans rather than ids: `memory_id` is
`secrets.token_hex(8)` and differs on every run, while "the replacement kept the
id" / "the edit kept `created_at`" are what the port has to reproduce.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_memory_write.py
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

from fastapi import HTTPException  # noqa: E402

from agent.tools.memory_notes import (  # noqa: E402
    DEFAULT_MAX_PROMPT_CHARS,
    MAX_BODY_CHARS,
    MAX_DESCRIPTION_CHARS,
    MAX_MEMORIES,
    MAX_NAME_CHARS,
    MAX_PROMPT_CHARS,
    MEMORY_TYPES,
    memory_slug,
)
from commons import state  # noqa: E402
from commons.schemas.memories import (  # noqa: E402
    MemoryBatchDeleteRequest,
    MemoryConfigRequest,
    MemoryCreateRequest,
    MemoryUpdateRequest,
)
from dao.memories import MemoryCreate  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402
from routes import admin_api, memory_api  # noqa: E402

OUT = Path(__file__).with_name("memory_write.json")

# Fields of a stored note that are neither the random id nor the clock.
ROW_FIELDS = ("name", "type", "description", "body", "source_task_id")

# The switches' defaults, as `load_startup_config` would leave them with no row.
STATE_DEFAULTS = (True, True, DEFAULT_MAX_PROMPT_CHARS, "default")

# A note the update cases start from.
BASE = {"name": "base-note", "type": "project", "description": "基础描述", "body": "基础正文"}


def fresh_store(directory: Path) -> _SqliteTaskStore:
    """A new database with the real schema and nothing in it."""
    return _SqliteTaskStore(directory / "monitor_tasks.db")


def reset_state(store: _SqliteTaskStore) -> None:
    """Model a server that just started against this database."""
    state.monitor_store = store
    (
        state.memories_enabled,
        state.memories_auto_extract,
        state.memories_max_prompt_chars,
        state.memories_source,
    ) = STATE_DEFAULTS


def seed(store: _SqliteTaskStore, rows: list[dict]) -> list:
    """Insert the notes a case starts from, returning the stored entities."""
    return [
        store.upsert_memory(
            MemoryCreate(
                name=row["name"],
                memory_type=row.get("type", "project"),
                description=row.get("description", ""),
                body=row.get("body", "正文"),
                source_task_id=row.get("source_task_id", ""),
            )
        )
        for row in rows
    ]


def seed_filler(store: _SqliteTaskStore, count: int) -> None:
    """Insert `count` notes in one transaction, for the 200-note ceiling."""
    now = datetime.now(UTC).isoformat()
    rows = [
        (
            f"{index:016x}",
            f"filler-{index:03d}",
            "project",
            f"填充记忆 {index}",
            "填充正文",
            "",
            now,
            now,
        )
        for index in range(count)
    ]
    with store._lock:
        store._conn.executemany(
            "INSERT INTO memories (memory_id, name, type, description, body,"
            " source_task_id, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            rows,
        )
        store._conn.commit()


def row_of(memory) -> dict:
    return {field: getattr(memory, field) for field in ROW_FIELDS}


def store_shape(store: _SqliteTaskStore, focus: str | None) -> dict:
    """The library after the case.

    A case that seeded 200 rows records the count plus the one row it was about,
    rather than 200 identical filler rows: the JSON stays readable and the test
    still sees every row whenever the library is small enough to look at.
    """
    stored = [row_of(memory) for memory in store.list_memories()]
    shape: dict = {"count": len(stored)}
    if len(stored) <= 6:
        shape["rows"] = stored
    elif focus is not None:
        shape["focus"] = next((row for row in stored if row["name"] == focus), None)
    return shape


def refusal(error: HTTPException) -> dict:
    return {"ok": False, "status": error.status_code, "detail": error.detail}


def schema_refusal(error: Exception) -> dict:
    """What pydantic answered: the status and which fields it refused."""
    fields = sorted({str(item["loc"][-1]) for item in error.errors()})  # type: ignore[attr-defined]
    return {"ok": False, "status": 422, "fields": fields}


def run_case(
    op: str,
    label: str,
    payload: dict,
    start: list[dict] | None = None,
    filler: int = 0,
    focus: str | None = None,
) -> None:
    """Run one case in its own database and append what it decided."""
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        store = fresh_store(Path(directory))
        reset_state(store)
        try:
            seeded = seed(store, start or [])
            if filler:
                seed_filler(store, filler)
            before = seeded[0] if seeded else None
            expected = dispatch(op, payload, seeded, store, before)
            expected["store"] = store_shape(store, focus)
        finally:
            store._conn.close()
    cases.append(
        {
            "op": op,
            "label": label,
            "payload": payload,
            "start": start or [],
            "filler": filler,
            "focus": focus,
            "expected": expected,
        }
    )


def dispatch(op: str, payload: dict, seeded: list, store, before) -> dict:
    if op == "create":
        return do_create(payload, seeded, store, before)
    if op == "update":
        return do_update(payload, seeded, store, before)
    if op == "update_missing":
        return do_update(payload, [], store, None, missing=True)
    if op == "delete":
        return do_delete(seeded, store)
    if op == "delete_missing":
        return do_delete([], store)
    if op == "batch":
        return do_batch(payload, seeded, store)
    if op == "config":
        return do_config(payload, store, seeded)
    raise SystemExit(f"unknown op {op}")


def same_id(before, after) -> bool | None:
    return None if before is None else before.memory_id == after.memory_id


def kept_created_at(before, after) -> bool | None:
    return None if before is None else before.created_at == after.created_at


def changed_updated_at(before, after) -> bool | None:
    return None if before is None else before.updated_at != after.updated_at


def do_create(payload: dict, seeded: list, store, before) -> dict:
    try:
        request = MemoryCreateRequest(**payload)
    except Exception as error:  # noqa: BLE001 - pydantic's ValidationError
        return schema_refusal(error)
    try:
        memory = asyncio.run(memory_api.save_memory(request))
    except HTTPException as error:
        return refusal(error)
    stored = store.get_memory_by_name(memory.name)
    return {
        "ok": True,
        "status": 200,
        "value": row_of(memory),
        "same_id_as_seeded": same_id(before, stored),
        "created_at_kept": kept_created_at(before, stored),
        "updated_at_changed": changed_updated_at(before, stored),
    }


def do_update(payload: dict, seeded: list, store, before, missing: bool = False) -> dict:
    try:
        request = MemoryUpdateRequest(**payload)
    except Exception as error:  # noqa: BLE001
        return schema_refusal(error)
    memory_id = "missing-memory-id" if missing else seeded[0].memory_id
    try:
        memory = asyncio.run(memory_api.update_memory(memory_id, request))
    except HTTPException as error:
        return refusal(error)
    stored = store.get_memory(memory_id)
    return {
        "ok": True,
        "status": 200,
        "value": row_of(memory),
        "same_id_as_seeded": same_id(before, stored),
        "created_at_kept": kept_created_at(before, stored),
        "updated_at_changed": changed_updated_at(before, stored),
    }


def do_delete(seeded: list, store) -> dict:
    memory_id = seeded[0].memory_id if seeded else "missing-memory-id"
    try:
        first = asyncio.run(memory_api.delete_memory(memory_id))
        first = {"ok": True, "status": 200, "deleted": first["deleted"]}
    except HTTPException as error:
        first = refusal(error)
    try:
        second = asyncio.run(memory_api.delete_memory(memory_id))
        second = {"ok": True, "status": 200, "deleted": second["deleted"]}
    except HTTPException as error:
        second = refusal(error)
    return {"ok": True, "first": first, "second": second}


def do_batch(payload: dict, seeded: list, store) -> dict:
    ids = [memory.memory_id for memory in seeded]
    request_ids = ids[: payload.get("take", len(ids))]
    request_ids = request_ids + payload.get("extra", [])
    try:
        request = MemoryBatchDeleteRequest(**payload.get("body", {"memory_ids": request_ids}))
    except Exception as error:  # noqa: BLE001
        return schema_refusal(error)
    try:
        return {"ok": True, "status": 200, "deleted": asyncio.run(
            memory_api.delete_memories(request)
        )["deleted"]}
    except HTTPException as error:
        return refusal(error)


def do_config(payload: dict, store, seeded: list) -> dict:
    try:
        request = MemoryConfigRequest(**payload)
    except Exception as error:  # noqa: BLE001
        return schema_refusal(error)
    try:
        response = asyncio.run(memory_api.set_memory_config(request))
    except HTTPException as error:
        return refusal(error)
    row = store._conn.execute(
        "SELECT value FROM settings WHERE key = 'memory_config'"
    ).fetchone()
    enabled, auto_extract, chars, source = admin_api._load_memory_config()
    return {
        "ok": True,
        "status": 200,
        # What the live route answers (it echoes `commons.state`, which the write
        # just overwrote — so a stored 0 comes back as 0 here).
        "response": response.model_dump(mode="json"),
        # What the row holds, character for character (`json.dumps` defaults).
        "stored": None if row is None else row["value"],
        # What the next start reads back (a stored 0 becomes the default).
        "reloaded": {
            "enabled": enabled,
            "auto_extract": auto_extract,
            "max_prompt_chars": chars,
            "source": source,
        },
    }


cases: list[dict] = []


def add(op: str, label: str, payload: dict, start=None, filler: int = 0, focus=None) -> None:
    start = start or []
    run_case(op, label, payload, start, filler, focus)


def create(label: str, payload: dict, start=None, filler: int = 0) -> None:
    focus = memory_slug(payload.get("name", "")) or None
    add("create", label, payload, start, filler, focus)


# ---------------------------------------------------------------- create: slugs
create("name 折叠成 slug", {"name": "  Release Notes: v2!  ", "type": "project",
                            "description": "关于发布", "body": "正文"})
create("中文名称原样保留", {"name": "项目偏好：用中文", "type": "user",
                            "description": "语言", "body": "用中文回答"})
create("前后破折号被去掉", {"name": "---abc---", "type": "reference",
                            "description": "", "body": "正文"})
create("只有分隔符的名称被拒绝", {"name": "---", "type": "project",
                                  "description": "", "body": "正文"})
create("空白名称被拒绝", {"name": "   ", "type": "project",
                          "description": "", "body": "正文"})
create("同名保存替换旧内容", {"name": "Same Name", "type": "feedback",
                              "description": "新的描述", "body": "新正文"},
       start=[{"name": "same-name", "type": "user", "description": "旧描述", "body": "旧正文",
               "source_task_id": "task-old"}])
create("description 折叠空白", {"name": "collapse", "type": "project",
                                "description": "  a \n b    c ", "body": "正文"})
create("description 可以为空", {"name": "no-description", "type": "project", "body": "正文"})
create("body 原样保存不 trim", {"name": "raw-body", "type": "project",
                                "description": "", "body": "  正文  "})
create("body 只有空格被接受", {"name": "space-body", "type": "project",
                                "description": "", "body": "   "})

# ------------------------------------------------------------- create: schema
create("body 为空被拒", {"name": "empty-body", "type": "project", "body": ""})
create("名称 48 字是边界", {"name": "a" * MAX_NAME_CHARS, "type": "project",
                            "description": "", "body": "正文"})
create("名称 49 字被拒", {"name": "a" * (MAX_NAME_CHARS + 1), "type": "project",
                          "description": "", "body": "正文"})
create("description 200 字是边界", {"name": "long-description", "type": "project",
                                    "description": "字" * MAX_DESCRIPTION_CHARS, "body": "正文"})
create("description 201 字被拒", {"name": "too-long-description", "type": "project",
                                  "description": "字" * (MAX_DESCRIPTION_CHARS + 1), "body": "正文"})
create("body 4000 字是边界", {"name": "long-body", "type": "project",
                              "description": "", "body": "字" * MAX_BODY_CHARS})
create("body 4001 字被拒", {"name": "too-long-body", "type": "project",
                            "description": "", "body": "字" * (MAX_BODY_CHARS + 1)})
create("未知类型被拒", {"name": "bad-type", "type": "note", "description": "", "body": "正文"})
create("缺 type 被拒", {"name": "no-type", "description": "", "body": "正文"})
create("缺 name 被拒", {"type": "project", "description": "", "body": "正文"})

# --------------------------------------------------------- create: 200 ceiling
create("第 201 条被拒", {"name": "one-more", "type": "project", "description": "",
                         "body": "正文"}, filler=MAX_MEMORIES)
create("满库仍可同名替换", {"name": "filler-000", "type": "project", "description": "改写",
                            "body": "新正文"}, filler=MAX_MEMORIES)

# ---------------------------------------------------------------- update
BASE_START = [BASE]
add("update", "空补丁只动 updated_at", {}, BASE_START)
add("update", "改名写成 slug", {"name": "  New Name  "}, BASE_START)
add("update", "改名只有分隔符被拒", {"name": "---"}, BASE_START)
add("update", "改成别人的名字冲突", {"name": "other-note"},
    BASE_START + [{"name": "other-note", "body": "别人的正文"}], focus="base-note")
add("update", "改成自己的名字不冲突", {"name": "base-note"}, BASE_START)
add("update", "description 折叠空白", {"description": "  a  b "}, BASE_START)
add("update", "description 为 null 表示不改", {"description": None}, BASE_START)
add("update", "body 只有空格被接受", {"body": "   "}, BASE_START)
add("update", "body 为空被拒", {"body": ""}, BASE_START)
add("update", "name 为 null 表示不改", {"name": None}, BASE_START)
add("update", "未知类型被拒", {"type": "nope"}, BASE_START)
add("update_missing", "未知 id 是 404", {}, BASE_START)
add("update_missing", "未知 id 先过 schema", {"body": ""}, BASE_START)

# ---------------------------------------------------------------- delete
add("delete", "删除两次，第二次是 404", {}, BASE_START)
add("delete_missing", "未知 id 是 404", {}, BASE_START)

# ---------------------------------------------------------------- batch
add("batch", "删掉三条并忽略不存在的 id", {"take": 3, "extra": ["missing-id"]},
    [{"name": "b1"}, {"name": "b2"}, {"name": "b3"}])
add("batch", "只删存在的那一条", {"take": 1, "extra": ["", "missing-id"]},
    [{"name": "c1"}, {"name": "c2"}])
add("batch", "空列表什么也不删", {"take": 0}, [{"name": "d1"}])
add("batch", "缺 memory_ids 字段就是空列表", {"body": {}}, [{"name": "e1"}])

# ---------------------------------------------------------------- config
add("config", "空请求写代码默认值", {}, [{"name": "one"}, {"name": "two"}])
add("config", "只写 enabled，另两项回默认", {"enabled": False}, [{"name": "one"}])
add("config", "存 0 后重读是默认值", {"enabled": False, "auto_extract": False,
                                      "max_prompt_chars": 0}, [{"name": "one"}])
add("config", "上限 12000 接受", {"max_prompt_chars": MAX_PROMPT_CHARS})
add("config", "上限 12001 被拒", {"max_prompt_chars": MAX_PROMPT_CHARS + 1})
add("config", "负数被拒", {"max_prompt_chars": -1})
add("config", "字符串 no 被 lax 模式读成 false", {"enabled": "no"})
add("config", "字符串数字被读成整数", {"max_prompt_chars": "3000"})

payload = {
    "generated_at": datetime.now(UTC).isoformat(),
    "limits": {
        "name_chars": MAX_NAME_CHARS,
        "description_chars": MAX_DESCRIPTION_CHARS,
        "body_chars": MAX_BODY_CHARS,
        "memories": MAX_MEMORIES,
        "prompt_chars": MAX_PROMPT_CHARS,
        "default_prompt_chars": DEFAULT_MAX_PROMPT_CHARS,
    },
    "types": list(MEMORY_TYPES),
    "fields": list(ROW_FIELDS),
    "cases": cases,
}
OUT.write_text(json.dumps(payload, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")

accepted = sum(1 for case in cases if case["expected"].get("ok"))
rejected = sum(1 for case in cases if case["expected"].get("ok") is False)
print(f"wrote {OUT}")
print(f"{len(cases)} cases: {accepted} accepted, {rejected} rejected")
