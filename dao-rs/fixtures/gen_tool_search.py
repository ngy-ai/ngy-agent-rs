"""Dump the tools page's search filter.

`ToolManager.jsx` filters with `matchesKeyword` over four arguments, and two of them
are easy to miss by reading quickly:

    matchesKeyword(search,
                   tool.name,
                   tool.description,                          // English source
                   localizedText(tool, locale)?.description,  // zh-CN translation
                   (tool.agent_ids || []).join(" "))          // agent **ids**

The page says so in a comment above the memo: both languages stay searchable, the
toggle changes what is shown and not what a keyword can find. And `agent_ids` are
ids, not names — `routes/tool_api.py::_agent_ids_by_tool` takes `agent.agent_id`.

Two halves, each recorded the way it is actually true:

* the rows come from the real route (`GET /api/tools`) on a **copy** of the
  application's database: a copy keeps the ids, so these rows are the same rows
  `fixtures/tools.json` carries and the Rust catalog can be compared to both;
* the filter is the real JavaScript: `HARNESS` cuts the page's
  `const filtered = useMemo(...)` out by text, replaces `useMemo` with an immediate
  call, and injects `matchesKeyword` (from `shared.jsx`) and `localizedText` (from
  `toolMeta.js`) as their real source.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_tool_search.py
"""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi.testclient import TestClient  # noqa: E402

import dao.base  # noqa: E402
import main  # noqa: E402
from commons import state  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("tool_search.json")
ADMIN = ROOT / "web-admin" / "src" / "components" / "admin"
LOCALE = ROOT / "web-admin" / "src" / "locales" / "zh-CN.json"
LIVE_DB = ROOT / "monitor_tasks.db"
LOCALE_TAG = "zh-CN"

# Keywords with a job each. `matchesKeyword`'s own branches come first, then one
# needle per column:
#
#   name            todo_write / Todo_Write / TODO_WRITE / grep / web_
#   description     durable       (memory_save, English only)
#   description_zh  有序清单       (todo_write, Chinese only)
#                   记忆笔记 / 前置依赖 / 保险柜
#   agent_ids       plan / d21796d8   (a built-in id, and a uuid's first eight)
#   学习            the uuid agent's *name* — finds nothing, because `agent_ids`
#                   carries the id and the name is nowhere in the other three columns
#
# `build` is here as the whole-catalog needle: that agent's `tool_names` is null,
# so it is joined into every row.
KEYWORDS = [
    "",
    "   ",
    "\t\n ",
    "todo_write",
    "Todo_Write",
    "TODO_WRITE",
    "grep",
    "web_",
    "Create",
    "CREATE",
    "durable",
    "有序清单",
    "记忆笔记",
    "前置依赖",
    "保险柜",
    "plan",
    "build",
    "d21796d8",
    "学习",
    "-",
    "_",
    ".",
    "not-a-real-needle",
]

HARNESS = """
import { readFileSync, writeFileSync } from "node:fs"

const input = JSON.parse(readFileSync(process.argv[2], "utf8"))
const shared = readFileSync(input.shared, "utf8")
const toolMeta = readFileSync(input.tool_meta, "utf8")

function blockFrom(source, marker, open = "{", close = "}") {
  const start = source.indexOf(marker)
  if (start < 0) throw new Error(`not found: ${marker}`)
  let index = source.indexOf(open, start)
  let depth = 0
  for (let cursor = index; cursor < source.length; cursor += 1) {
    const char = source[cursor]
    if (char === open) depth += 1
    else if (char === close) {
      depth -= 1
      if (depth === 0) return source.slice(start, cursor + 1)
    }
  }
  throw new Error(`unbalanced: ${marker}`)
}

/** The page's one `const filtered = useMemo(...)`, whole. */
function memoExpression(source) {
  const start = source.indexOf("const filtered = useMemo(")
  if (start < 0) throw new Error("no const filtered = useMemo(")
  const open = source.indexOf("(", start)
  let depth = 0
  for (let cursor = open; cursor < source.length; cursor += 1) {
    const char = source[cursor]
    if (char === "(") depth += 1
    else if (char === ")") {
      depth -= 1
      if (depth === 0) {
        const text = source.slice(open + 1, cursor)
        if (!text.includes("useMemo")) return `useMemo(${text})`
        throw new Error("the cut stopped inside the expression")
      }
    }
  }
  throw new Error("unbalanced useMemo")
}

/** The arguments of the page's one `matchesKeyword(search, …)` call. */
function callArguments(source) {
  const start = source.indexOf("matchesKeyword(")
  if (start < 0) throw new Error("no matchesKeyword( call")
  const open = source.indexOf("(", start)
  let depth = 0
  for (let cursor = open; cursor < source.length; cursor += 1) {
    const char = source[cursor]
    if (char === "(") depth += 1
    else if (char === ")") {
      depth -= 1
      if (depth === 0) return source.slice(open + 1, cursor)
    }
  }
  throw new Error("unbalanced call")
}

function splitTopLevel(text) {
  const parts = []
  let depth = 0
  let current = ""
  for (const char of text) {
    if (char === "(" || char === "[") depth += 1
    else if (char === ")" || char === "]") depth -= 1
    if (char === "," && depth === 0) {
      parts.push(current)
      current = ""
    } else {
      current += char
    }
  }
  parts.push(current)
  return parts.map((part) => part.trim()).filter(Boolean)
}

/**
 * What each argument reads, named after the column it takes it from. The third
 * argument is not a column but a call (`localizedText(tool, locale)?.description`),
 * so it is named for the column it stands for; everything else takes its own field
 * name. A dropped argument loses a label here, which is what the Rust constant is
 * compared against.
 */
function argumentLabels(source) {
  const args = splitTopLevel(callArguments(source))
  return args.slice(1).map((arg) => {
    if (arg.startsWith("localizedText(")) return "description_zh"
    const field = arg.match(/\\.([a-z_]+)/)
    if (!field) throw new Error(`cannot name the column of: ${arg}`)
    return field[1]
  })
}

const prelude = [
  blockFrom(shared, "export function matchesKeyword").replace(/^export /, ""),
  blockFrom(toolMeta, "export function localizedText").replace(/^export /, ""),
].join("\\n")

const source = readFileSync(input.file, "utf8")
const expression = memoExpression(source)
const view = new Function(
  "SEARCH",
  "ROWS",
  "LOCALE",
  "TRANSLATE",
  `
const useMemo = (fn) => fn();
const search = SEARCH;
const tools = ROWS;
const locale = LOCALE;
const translate = TRANSLATE;
${prelude}
return ${expression};
`,
)

const locale = input.locale_tag
const translate = (key) => input.locale[key] ?? key
const fields = argumentLabels(source)
const cases = input.keywords.map((keyword) => ({
  keyword,
  hits: view(keyword, input.rows, locale, translate).map((row) => row.name),
}))

writeFileSync(process.argv[3], JSON.stringify({ fields, cases }, null, 1))
"""


def live_counts() -> dict[str, int]:
    """Row counts in the application's own database, read-only: a tripwire."""
    import sqlite3

    if not LIVE_DB.is_file():
        return {}
    conn = sqlite3.connect(f"file:{LIVE_DB}?mode=ro", uri=True)
    try:
        return {
            table: conn.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
            for table in ("agents", "tasks")
        }
    finally:
        conn.close()


def generate() -> None:
    if not LIVE_DB.is_file():
        raise SystemExit(f"missing database: {LIVE_DB}")

    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        copy = Path(directory) / "monitor_tasks.db"
        # A copy, because the store's constructor migrates whatever it opens and the
        # production file belongs to the running server. A copy keeps the agent ids,
        # so these rows are the same ones `tools.json` was dumped from.
        shutil.copyfile(LIVE_DB, copy)
        dao.base.TASK_DB_PATH = copy
        store = _SqliteTaskStore(copy)
        state.monitor_store = store
        before = live_counts()
        try:
            client = TestClient(main.app, raise_server_exceptions=False)
            response = client.get("/api/tools")
            if response.status_code != 200:
                raise SystemExit(f"GET /api/tools failed: {response.status_code} {response.text}")
            tools = response.json()["tools"]
        finally:
            store.close()
        after = live_counts()
        if after != before:
            raise SystemExit(f"the read wrote to {LIVE_DB}: {before} -> {after}")

        rows = [
            {
                "name": tool["name"],
                "description_en": tool["description"],
                "description_zh": ((tool.get("description_i18n") or {}).get(LOCALE_TAG) or {}).get(
                    "description", ""
                ),
                "agent_ids": tool["agent_ids"],
            }
            for tool in tools
        ]

        payload = {
            "file": str(ADMIN / "ToolManager.jsx"),
            "shared": str(ADMIN / "shared.jsx"),
            "tool_meta": str(ADMIN / "toolMeta.js"),
            "locale": json.loads(LOCALE.read_text(encoding="utf-8")),
            "locale_tag": LOCALE_TAG,
            "keywords": KEYWORDS,
            # The rows the harness filters are the route's rows, `description_i18n`
            # and all — `localizedText` reads it. The Rust side only needs the
            # columns below, so the fixture does not carry the structure twice
            # (`tools.json` already has it).
            "rows": tools,
        }

        harness = Path(directory) / "harness.mjs"
        input_path = Path(directory) / "input.json"
        output_path = Path(directory) / "output.json"
        harness.write_text(HARNESS, encoding="utf-8")
        input_path.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
        subprocess.run(["node", str(harness), str(input_path), str(output_path)], check=True)
        filtered = json.loads(output_path.read_text(encoding="utf-8"))

    output = {
        "_source": (
            "routes/tool_api.py GET /api/tools on a copy of monitor_tasks.db; "
            "ToolManager.jsx's `const filtered = useMemo(...)` evaluated by node with "
            "matchesKeyword (shared.jsx) and localizedText (toolMeta.js) inlined"
        ),
        "fields": filtered["fields"],
        "keywords": KEYWORDS,
        "rows": rows,
        "cases": filtered["cases"],
    }
    OUT.write_text(json.dumps(output, ensure_ascii=False, indent=1), encoding="utf-8")
    print(
        f"wrote {OUT.name}: {len(rows)} tools, {len(output['cases'])} keywords, "
        f"fields {output['fields']}"
    )


if __name__ == "__main__":
    raise SystemExit(generate())
