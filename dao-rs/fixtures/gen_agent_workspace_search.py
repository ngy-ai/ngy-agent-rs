"""Dump the agent and workspace pages' search filters.

Both pages filter in the browser with `matchesKeyword` from `admin/shared.jsx`, over a
**hand-written argument list**:

    AgentManager.jsx      matchesKeyword(search,
                            agentDisplayName(agent, translate),
                            agent.description,
                            (agent.tool_names || []).join(" "),
                            (agent.skill_names || []).join(" "))
    WorkspaceManager.jsx  matchesKeyword(search, workspace.name, workspace.root_path)

The agent list is the interesting one: the first argument is not a column but a
function, so the text a row is found by depends on the locale — a built-in agent's
`name` in the table is `Build`, while the needle `构建` matches it because
`agentDisplayName` translates it. The port followed `agent.name` at first (ADR-045);
ADR-346 aligned the table and the filter with the source, so each row now records the
`display_name` the source actually searches and shows.

Two halves, each recorded the way it is actually true:

* the rows come from the real routes (`GET /api/agents`, `GET /api/workspaces`) on a
  temporary database seeded through the same routes — the three built-in agents are
  inserted by the schema itself, so the seed only adds two;
* the filter is the real JavaScript: `HARNESS` below cuts the page's
  `const filtered = useMemo(...)` out by text and calls it once per keyword, with the
  page's own `agentDisplayName` / `BUILTIN_AGENT_LABEL_KEYS` inlined and `translate`
  reading the real `zh-CN.json`.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_agent_workspace_search.py
"""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi.testclient import TestClient  # noqa: E402

import main  # noqa: E402
from commons import state  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("agent_workspace_search.json")
ADMIN = ROOT / "web-admin" / "src" / "components" / "admin"
LOCALE = ROOT / "web-admin" / "src" / "locales" / "zh-CN.json"
# The application's own database. Nothing here may write to it: `state.monitor_store`
# is rebound to the temporary file below, and `live_counts` checks that it worked.
LIVE_DB = ROOT / "monitor_tasks.db"

# The three built-in agents come from `MODE_CONFIGS` and the schema inserts them, so
# they are not seeded. They are the reason this fixture has a `display_name` column at
# all: only a built-in row goes through `BUILTIN_AGENT_LABEL_KEYS`.
#
# The two additions split the four arguments of the agent predicate:
#   `补丁` lives only in a description, `grep` only in a tool list (plus `ask`),
#   `self_reflect` only in a skill list, `搬运工` only in a name. Without them a column
#   could be dropped from the argument list without changing a single answer.
SEED_AGENTS = [
    {
        "name": "代码审查员",
        "description": "审阅补丁并指出风险",
        "system_prompt": "Review the patch and list the risks it introduces.",
        "tool_names": ["read_file", "grep"],
        "skill_names": ["step_by_step"],
    },
    {
        "name": "夜间搬运工",
        "description": "整理目录并保持命名一致",
        "system_prompt": "Move files into the agreed layout.",
        "tool_names": None,
        "skill_names": [],
    },
]

# One workspace per column: `实验场` is only a name, `lab-python` only a path, and the
# third one starts on a drive letter no other row uses.
SEED_WORKSPACES = [
    {"name": "实验室", "root_path": "E:/projects/ngy-rust-agent"},
    {"name": "实验场", "root_path": "E:/projects/ngy-lab-python"},
    {"name": "临时工地", "root_path": "D:/scratch"},
]

# Keywords with a job each, `matchesKeyword`'s branches first (empty, whitespace-only,
# case-only), then one needle per column:
#
#   agents      display_name: 构建 / 问答 / 规划   name: 搬运工
#               description: 补丁               tool_names: grep / read_file
#               skill_names: self_reflect
#   workspaces  name: 实验场                    root_path: lab-python / E:/projects
#
# `build` is in the agent list on purpose and finds nothing: the source's first
# argument is `agentDisplayName`, so a built-in row answers to its translated name
# (构建) and its English `name` is not searchable at all. The port shows `agent.name`
# (ADR-017), so the same needle finds the row there. Both directions are recorded.
AGENT_KEYWORDS = [
    "",
    "   ",
    "\t\n ",
    "构建",
    "问答",
    "规划",
    "build",
    "BUILD",
    "  Build  ",
    "plan",
    "搬运工",
    "搬运",
    "补丁",
    "审阅",
    "grep",
    "read_file",
    "self_reflect",
    "cite_sources",
    "step_by_step",
    "read-only",
    "-",
    ".",
    "not-a-real-needle",
]

WORKSPACE_KEYWORDS = [
    "",
    "   ",
    "\t\n ",
    "实验场",
    "实验室",
    "lab-python",
    "ngy-rust-agent",
    "E:/projects",
    "e:/projects",
    "D:/scratch",
    "scratch",
    "临时",
    "-",
    "/",
    ".",
    "not-a-real-needle",
]

KEYWORDS = sorted({*AGENT_KEYWORDS, *WORKSPACE_KEYWORDS})

HARNESS = """
import { readFileSync, writeFileSync } from "node:fs"

const input = JSON.parse(readFileSync(process.argv[2], "utf8"))
const shared = readFileSync(input.shared, "utf8")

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

/** The arguments of the page's one `matchesKeyword(search, …)` call, split at top level. */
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
 * What each argument reads, named after the column it takes it from: the first
 * argument is `agentDisplayName(agent, translate)` and is recorded as `display_name`;
 * everything else names its own column. A dropped argument loses a label here, which
 * is what the Rust side compares its constant against.
 */
function argumentLabels(source) {
  const args = splitTopLevel(callArguments(source))
  return args.slice(1).map((arg) => {
    if (arg.startsWith("agentDisplayName(")) return "display_name"
    const field = arg.match(/\\.([a-z_]+)/)
    if (!field) throw new Error(`cannot name the column of: ${arg}`)
    return field[1]
  })
}

const prelude = [
  blockFrom(shared, "export function matchesKeyword").replace(/^export /, ""),
  blockFrom(shared, "const BUILTIN_AGENT_LABEL_KEYS"),
  blockFrom(shared, "export function agentDisplayName").replace(/^export /, ""),
].join("\\n")

const locale = input.locale

const pages = input.pages.map((page) => {
  const source = readFileSync(page.file, "utf8")
  const expression = memoExpression(source)
  const labels = page.fields_from_text ? argumentLabels(source) : null
  // One function per page, built once: the component's state is an argument, so the
  // closure holds nothing from a previous case.
  const view = new Function(
    "SEARCH",
    "ROWS",
    "TRANSLATE",
    `
const useMemo = (fn) => fn();
const search = SEARCH;
const ${page.row_var} = ROWS;
const translate = TRANSLATE;
${prelude}
return ${expression};
`,
  )

  const translate = (key) => locale[key] ?? key

  // The port shows `agent.name` in the name column (ADR-017) and therefore searches
  // it, so the one place the two sides can differ is the first argument. The second
  // run is the source with exactly that argument replaced — recorded under its own key
  // so the test can say "same answer once the one declared difference is applied"
  // instead of "close enough". The replacement is asserted to happen once: if the
  // source renames the row variable, this throws rather than measuring the wrong thing.
  const withName = expression.replace("agentDisplayName(agent, translate)", "agent.name")
  if (page.page === "agents" && withName === expression) {
    throw new Error("the first argument is no longer agentDisplayName(agent, translate)")
  }
  const viewWithName =
    withName === expression
      ? null
      : new Function(
          "SEARCH",
          "ROWS",
          "TRANSLATE",
          `
const useMemo = (fn) => fn();
const search = SEARCH;
const ${page.row_var} = ROWS;
const translate = TRANSLATE;
${prelude}
return ${withName};
`,
        )

  const cases = page.keywords.map((keyword) => {
    const hits = view(keyword, page.rows, translate).map((row) => row.mask)
    if (!viewWithName) return { keyword, hits }
    return {
      keyword,
      hits,
      hits_with_name: viewWithName(keyword, page.rows, translate).map((row) => row.mask),
    }
  })

  return { page: page.page, fields: labels ?? proxyFields(source), cases }
})

/** The fields a page reads, by making every property of a stand-in report its own name. */
function proxyFields(source) {
  const args = splitTopLevel(callArguments(source))
  const rowArgs = args.slice(1).join(", ")
  const param = rowArgs.trim().split(".")[0]
  if (!param) throw new Error("no row parameter")
  const naming = new Proxy({}, { get: (_, key) => `\\u0000${String(key)}` })
  const read = new Function(param, `return [${rowArgs}]`)
  return read(naming).map((value) => value.replace("\\u0000", ""))
}

writeFileSync(process.argv[3], JSON.stringify(pages, null, 1))
"""


def rows_of(response: dict, key: str) -> list[dict]:
    if isinstance(response, list):
        return response
    return response[key]


def live_counts() -> dict[str, int]:
    """Row counts in the application's own database, read-only: a tripwire, not a source."""
    import sqlite3

    if not LIVE_DB.is_file():
        return {}
    conn = sqlite3.connect(f"file:{LIVE_DB}?mode=ro", uri=True)
    try:
        return {
            table: conn.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
            for table in ("agents", "workspaces")
        }
    finally:
        conn.close()


def generate() -> None:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        database = Path(directory) / "monitor_tasks.db"
        store = _SqliteTaskStore(database)
        state.monitor_store = store
        before = live_counts()
        client = TestClient(main.app, raise_server_exceptions=False)

        for item in SEED_AGENTS:
            response = client.post("/api/agents", json=item)
            if response.status_code != 200:
                raise SystemExit(f"seed agent failed: {response.status_code} {response.text}")
        for item in SEED_WORKSPACES:
            response = client.post("/api/workspaces", json=item)
            if response.status_code != 200:
                raise SystemExit(f"seed workspace failed: {response.status_code} {response.text}")

        agents = [
            {
                "mask": f"<a{index}>",
                "agent_id": row["agent_id"],
                "name": row["name"],
                "description": row["description"],
                "tool_names": row["tool_names"],
                "skill_names": row["skill_names"],
                "is_builtin": row["is_builtin"],
            }
            for index, row in enumerate(rows_of(client.get("/api/agents").json(), "agents"))
        ]
        workspaces = [
            {
                "mask": f"<w{index}>",
                "workspace_id": row["workspace_id"],
                "name": row["name"],
                "root_path": row["root_path"],
            }
            for index, row in enumerate(
                rows_of(client.get("/api/workspaces").json(), "workspaces")
            )
        ]
        store._conn.close()
        after = live_counts()
        if after != before:
            raise SystemExit(f"the seeded routes wrote to {LIVE_DB}: {before} -> {after}")

        if not any(row["is_builtin"] for row in agents):
            raise SystemExit("the schema did not insert the built-in agents")

        payload = {
            "shared": str(ADMIN / "shared.jsx"),
            "locale": json.loads(LOCALE.read_text(encoding="utf-8")),
            "keywords": KEYWORDS,
            "pages": [
                {
                    "page": "agents",
                    "file": str(ADMIN / "AgentManager.jsx"),
                    "keywords": AGENT_KEYWORDS,
                    "row_var": "agents",
                    "fields_from_text": True,
                    "rows": agents,
                },
                {
                    "page": "workspaces",
                    "file": str(ADMIN / "WorkspaceManager.jsx"),
                    "keywords": WORKSPACE_KEYWORDS,
                    "row_var": "workspaces",
                    "fields_from_proxy": True,
                    "rows": workspaces,
                },
            ],
        }

        harness = Path(directory) / "harness.mjs"
        input_path = Path(directory) / "input.json"
        output_path = Path(directory) / "output.json"
        harness.write_text(HARNESS, encoding="utf-8")
        input_path.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
        subprocess.run(["node", str(harness), str(input_path), str(output_path)], check=True)
        filtered = json.loads(output_path.read_text(encoding="utf-8"))

    # The id each row is recorded under is its mask: node answered with the mask, and
    # the Rust side only needs an identity, not the database's own id.
    locale = json.loads(LOCALE.read_text(encoding="utf-8"))
    builtin_label_keys = {"build": "modeBuild", "ask": "modeAsk", "plan": "modePlan"}

    def display_name(row: dict) -> str:
        if row["is_builtin"] and row["agent_id"] in builtin_label_keys:
            return locale[builtin_label_keys[row["agent_id"]]]
        return row["name"]

    rows_by_page = {
        "agents": [
            {
                "agent_id": row["mask"],
                "name": row["name"],
                "display_name": display_name(row),
                "description": row["description"],
                "tool_names": row["tool_names"],
                "skill_names": row["skill_names"],
                "is_builtin": row["is_builtin"],
            }
            for row in agents
        ],
        "workspaces": [
            {
                "workspace_id": row["mask"],
                "name": row["name"],
                "root_path": row["root_path"],
            }
            for row in workspaces
        ],
    }
    keywords_by_page = {"agents": AGENT_KEYWORDS, "workspaces": WORKSPACE_KEYWORDS}
    pages = [
        {
            "page": entry["page"],
            "fields": entry["fields"],
            "keywords": keywords_by_page[entry["page"]],
            "rows": rows_by_page[entry["page"]],
            "cases": entry["cases"],
        }
        for entry in filtered
    ]

    output = {
        "_source": (
            "GET /api/agents and /api/workspaces on a seeded temporary database +"
            " web-admin/src/components/admin/{shared,AgentManager,WorkspaceManager}.jsx"
            " evaluated by node, with translate reading locales/zh-CN.json"
        ),
        "keywords": KEYWORDS,
        "pages": pages,
    }
    OUT.write_text(json.dumps(output, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")

    for page in pages:
        picks = {
            "agents": ["构建", "build", "搬运工", "补丁", "grep", "self_reflect"],
            "workspaces": ["实验场", "lab-python", "E:/projects", "scratch"],
        }[page["page"]]
        counts = [
            f"{json.dumps(case['keyword'], ensure_ascii=False)}={len(case['hits'])}"
            for case in page["cases"]
            if case["keyword"] in picks
        ]
        print(f"{page['page']}: fields={page['fields']} " + " ".join(counts))


if __name__ == "__main__":
    generate()
