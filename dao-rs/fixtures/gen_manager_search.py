"""Dump the three manager pages' search filters: providers, models, MCP servers.

Each of those pages filters the list it already has, in the browser, with
`matchesKeyword` from `admin/shared.jsx` over a **hand-written argument list** — the
one thing that cannot be derived from the rows:

    ProviderManager.jsx  matchesKeyword(search, provider.name, provider.protocol, provider.base_url)
    ModelManager.jsx     matchesKeyword(search, model.name, model.provider_name, model.protocol, model.base_url)
    McpServerManager.jsx matchesKeyword(search, server.name, server.description, server.transport, server.target)

Drop a field and nothing crashes; the page just stops finding rows by that column. So
the fixture records, per page, **which fields the source passes** and what the real
function returned for them.

The two halves are recorded the way each one is actually true:

* the rows come from the real routes (`GET /api/providers`, `/api/models`,
  `/api/mcp-servers`) against a temporary database seeded through the same routes;
* the filter is the real JavaScript, run in node by `HARNESS` below: it pulls
  `matchesKeyword` out of `shared.jsx`, reads each manager's argument list as text,
  and builds the field reader from that text rather than from a list written here.

Seeded world: the three providers this machine has (same names and URLs) plus one
`anthropic` and one `gemini` provider. The additions are not decoration — every real
provider is `openai`, so without them `protocol` could be dropped from the argument
list without changing a single answer, and the fixture would prove nothing about it.
The MCP rows are the machine's one plus a `stdio` and an `http` row, for the same
reason (`transport` needs more than one value to matter).

Ids are masked to `<p0>`…, `<m0>`…, `<s0>`… so regenerating does not churn the file.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_manager_search.py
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
import routes.mcp_api as mcp_api  # noqa: E402
from commons import state  # noqa: E402
from dao.mcp import _SqliteMcpServerStore  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("manager_search.json")
WEB_ADMIN = ROOT / "web-admin"
ADMIN = WEB_ADMIN / "src" / "components" / "admin"
# Where the application's own database lives. Nothing here may write to it: the MCP
# marketplace store is a module-level singleton (`dao.mcp.mcp_store`) that the router
# imported by name, so `state.monitor_store` is not enough to redirect it — a first
# version of this script posted three rows into that file before the count check below
# existed.
LIVE_DB = ROOT / "monitor_tasks.db"

SEED_PROVIDERS = [
    {
        "name": "openai · http://localhost:11434/v1",
        "protocol": "openai",
        "base_url": "http://localhost:11434/v1",
        "api_key": "",
        "rpm_limit": 10,
    },
    {
        "name": "agnes-ai.com",
        "protocol": "openai",
        "base_url": "https://apihub.agnes-ai.com/v1",
        "api_key": "key-agnes",
        "rpm_limit": 10,
    },
    {
        "name": "haimacloud",
        "protocol": "openai",
        "base_url": "https://api.haimacloud.com/v1",
        "api_key": "",
        "rpm_limit": 0,
    },
    {
        "name": "Anthropic 官方",
        "protocol": "anthropic",
        "base_url": "https://api.anthropic.com",
        "api_key": "key-anthropic",
        "rpm_limit": 30,
    },
    {
        "name": "本地 Gemini",
        "protocol": "gemini",
        "base_url": "https://generativelanguage.googleapis.com/v1beta",
        "api_key": "",
        "rpm_limit": 0,
    },
    # A name that says nothing about its URL, so the models page can tell
    # `provider_name` apart from `base_url` (a row whose name is its host cannot).
    {
        "name": "第三家 ISP",
        "protocol": "openai",
        "base_url": "https://relay.example.net/v1",
        "api_key": "",
        "rpm_limit": 0,
    },
    # The only provider whose protocol appears nowhere else in its own row, so the
    # providers page can tell `protocol` apart from `name` and `base_url`.
    {
        "name": "Claude 兼容层",
        "protocol": "anthropic_compatible",
        "base_url": "https://compat.example.com/v1",
        "api_key": "",
        "rpm_limit": 0,
    },
]

# `provider_index` names a provider above; the model screen shows the provider's name,
# protocol and URL, so this is also what makes those three columns distinguishable.
SEED_MODELS = [
    {"name": "ornith-1.5:9b", "provider_index": 0},
    {"name": "granite4.2:3b", "provider_index": 0},
    {"name": "qwen3:0.6b", "provider_index": 0},
    {"name": "agnes-3.0-flash", "provider_index": 1},
    {"name": "deepseek-v4-pro", "provider_index": 2},
    {"name": "claude-sonnet-4", "provider_index": 3},
    {"name": "gemini-2.5-pro", "provider_index": 4},
    {"name": "relay-mini", "provider_index": 5},
]

# The machine's own row, with its quoted local npx path shortened so the fixture does
# not carry a home directory, plus one row per transport the original does not have.
SEED_SERVERS = [
    {
        "name": "@modelcontextprotocol/server-everything",
        "description": "https://modelscope.cn/mcp/servers/@modelcontextprotocol/everything",
        "transport": "stdio",
        "target": "npx -y @modelcontextprotocol/server-everything",
    },
    {
        "name": "Files",
        "description": "读本地文件的参考服务",
        "transport": "stdio",
        "target": "npx -y @modelcontextprotocol/server-filesystem",
    },
    {
        "name": "Docs",
        "description": "文档站点的 Streamable HTTP 服务",
        "transport": "http",
        "target": "https://example.com/mcp",
    },
]

# Keywords with a job each. The branches of `matchesKeyword` first (empty,
# whitespace-only, case-only difference), then at least one value that lives in
# exactly one column of each page — otherwise a field could be dropped from the
# argument list without changing a single answer:
#
#   providers  name: 第三家    protocol: compatible    base_url: relay.example.net
#   models     name: 9b        provider_name: ISP      protocol: openai
#              base_url: relay.example.net
#   mcp        name: Docs      description: 文件        transport: stdio
#              target: npx
KEYWORDS = [
    "",
    "   ",
    "openai",
    "OPENAI",
    "  OpenAI  ",
    "anthropic",
    "compatible",
    "claude",
    "gemini",
    "haimacloud",
    "agnes",
    "ISP",
    "第三家",
    "relay.example.net",
    "11434",
    "api.anthropic.com",
    "qwen",
    "9b",
    "relay-mini",
    "modelcontextprotocol",
    "Docs",
    "stdio",
    "http",
    "文件",
    "文档",
    "npx",
    "-",
    ".",
    ":",
    "not-a-real-needle",
]

HARNESS = """
import { readFileSync, writeFileSync } from "node:fs"

const input = JSON.parse(readFileSync(process.argv[2], "utf8"))
const shared = readFileSync(input.shared, "utf8")

function blockAfter(source, marker, open = "{", close = "}") {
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

/* eslint-disable no-new-func */
const matchesKeyword = new Function(
  `${blockAfter(shared, "export function matchesKeyword").replace(/^export /, "")}\\nreturn matchesKeyword;`,
)()

/** The arguments of the page's one `matchesKeyword(search, …)` call, as written. */
function callArguments(source) {
  const start = source.indexOf("matchesKeyword(search,")
  if (start < 0) throw new Error("no matchesKeyword(search, call")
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

// A row stand-in whose every field is its own name, so the same expression that reads
// a real row also reports which fields the source reads — in order, from the source.
const naming = new Proxy({}, { get: (_, key) => `\\u0000${String(key)}` })

const pages = input.pages.map((page) => {
  const source = readFileSync(page.file, "utf8")
  const args = callArguments(source)
  const rowArgs = args.slice(args.indexOf(",") + 1)
  const param = rowArgs.trim().split(".")[0]
  if (!param) throw new Error(`no row parameter in ${page.page}`)
  const read = new Function(param, `return [${rowArgs}]`)
  const fields = read(naming).map((value) => value.replace("\\u0000", ""))
  const cases = input.keywords.map((keyword) => ({
    keyword,
    hits: page.rows
      .filter((row) => matchesKeyword(keyword, ...read(row)))
      .map((row) => row[page.id_field]),
  }))
  return { page: page.page, fields, cases }
})

writeFileSync(process.argv[3], JSON.stringify(pages, null, 1))
"""


def run(command: list[str]) -> subprocess.CompletedProcess:
    return subprocess.run(command, check=True, text=True)


def rows_of(response: dict, key: str) -> list[dict]:
    """The list a GET returns, whether the route wraps it in a key or not."""
    if isinstance(response, list):
        return response
    return response[key]


def live_counts() -> dict[str, int]:
    """Row counts in the application's own database, read without opening it for write.

    A tripwire, not a data source: if a singleton was re-pointed wrongly, the damage
    shows up here and the script stops before writing a fixture full of rows that only
    exist because it polluted the live file.
    """
    import sqlite3

    if not LIVE_DB.is_file():
        return {}
    conn = sqlite3.connect(f"file:{LIVE_DB}?mode=ro", uri=True)
    try:
        return {
            table: conn.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
            for table in ("providers", "models", "mcp_servers")
        }
    finally:
        conn.close()


def generate() -> None:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        database = Path(directory) / "monitor_tasks.db"
        store = _SqliteTaskStore(database)
        # Both halves of the app are module-level singletons bound to the real file at
        # import, and the routers took them by name — so each one that this script is
        # about to write through has to be re-pointed, not just `state`.
        state.monitor_store = store
        mcp_api.mcp_store = _SqliteMcpServerStore(database)
        if mcp_api.mcp_store is not None and getattr(mcp_api.mcp_store, "_conn", None) is None:
            raise SystemExit("the MCP store did not open")
        before = live_counts()
        client = TestClient(main.app, raise_server_exceptions=False)

        provider_ids = [
            client.post("/api/providers", json=item).json()["provider_id"]
            for item in SEED_PROVIDERS
        ]
        for item in SEED_MODELS:
            client.post(
                "/api/models",
                json={
                    "name": item["name"],
                    "provider_id": provider_ids[item["provider_index"]],
                },
            )
        for item in SEED_SERVERS:
            client.post("/api/mcp-servers", json=item)

        providers = [
            {
                "provider_id": f"<p{index}>",
                "name": row["name"],
                "protocol": row["protocol"],
                "base_url": row["base_url"],
            }
            for index, row in enumerate(rows_of(client.get("/api/providers").json(), "providers"))
        ]
        models = [
            {
                "model_id": f"<m{index}>",
                "name": row["name"],
                "provider_name": row["provider_name"],
                "protocol": row["protocol"],
                "base_url": row["base_url"],
            }
            for index, row in enumerate(rows_of(client.get("/api/models").json(), "models"))
        ]
        servers = [
            {
                "mcp_id": f"<s{index}>",
                "name": row["name"],
                "description": row["description"],
                "transport": row["transport"],
                "target": row["target"],
            }
            for index, row in enumerate(rows_of(client.get("/api/mcp-servers").json(), "servers"))
        ]
        store._conn.close()
        mcp_api.mcp_store._conn.close()
        if live_counts() != before:
            raise SystemExit(
                f"the seeded routes wrote to {LIVE_DB}: {before} -> {live_counts()}"
            )

        payload = {
            "shared": str(ADMIN / "shared.jsx"),
            "keywords": KEYWORDS,
            "pages": [
                {
                    "page": "providers",
                    "file": str(ADMIN / "ProviderManager.jsx"),
                    "id_field": "provider_id",
                    "rows": providers,
                },
                {
                    "page": "models",
                    "file": str(ADMIN / "ModelManager.jsx"),
                    "id_field": "model_id",
                    "rows": models,
                },
                {
                    "page": "mcp",
                    "file": str(ADMIN / "McpServerManager.jsx"),
                    "id_field": "mcp_id",
                    "rows": servers,
                },
            ],
        }

        harness = Path(directory) / "harness.mjs"
        input_path = Path(directory) / "input.json"
        output_path = Path(directory) / "output.json"
        harness.write_text(HARNESS, encoding="utf-8")
        input_path.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
        run(["node", str(harness), str(input_path), str(output_path)])
        filtered = json.loads(output_path.read_text(encoding="utf-8"))

    rows_by_page = {"providers": providers, "models": models, "mcp": servers}
    pages = []
    for entry in filtered:
        pages.append(
            {
                "page": entry["page"],
                "fields": entry["fields"],
                "rows": rows_by_page[entry["page"]],
                "cases": entry["cases"],
            }
        )

    output = {
        "_source": (
            "GET /api/providers, /api/models, /api/mcp-servers on a seeded temporary"
            " database + web-admin/src/components/admin/{shared,ProviderManager,"
            "ModelManager,McpServerManager}.jsx evaluated by node"
        ),
        "keywords": KEYWORDS,
        "pages": pages,
    }
    OUT.write_text(json.dumps(output, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")

    for page in pages:
        counts = [
            f"{json.dumps(case['keyword'], ensure_ascii=False)}={len(case['hits'])}"
            for case in page["cases"]
            if case["keyword"] in ("", "anthropic", "文件", "11434")
        ]
        print(f"{page['page']}: fields={page['fields']} " + " ".join(counts))


if __name__ == "__main__":
    generate()
