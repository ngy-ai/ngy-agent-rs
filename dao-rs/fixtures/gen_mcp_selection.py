"""Record what `agentMcpSelection.js` does with a set of stored MCP entries.

The agent editor does not store "which marketplace rows are ticked": it stores a
resolved copy of each selected server, so a task keeps working after the row is
renamed or deleted. The two functions in that module are the only thing that
decides what that copy looks like, and they are the part of the editor a desktop
window has to reproduce exactly — a different reading of `mcp_id` here silently
rewrites the column.

The module itself is the source of truth, so this script bundles it with the
`esbuild` the web app already depends on and runs the real code in node. Nothing
is re-implemented in Python.

Usage (from anywhere):
    python rust/dao-rs/fixtures/gen_mcp_selection.py

Writes `mcp_selection.json` next to this file.
"""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
from pathlib import Path

FIXTURES = Path(__file__).resolve().parent
WEB_ADMIN = (FIXTURES / ".." / ".." / ".." / "ngy-py-agent" / "web-admin").resolve()
MODULE = WEB_ADMIN / "src" / "components" / "admin" / "agentMcpSelection.js"
ESBUILD = WEB_ADMIN / "node_modules" / ".bin" / "esbuild.cmd"
OUT = FIXTURES / "mcp_selection.json"

# Four marketplace rows. `Pad ` keeps its trailing space on purpose: the lookup
# map is keyed by the stored name, and the agent's side is trimmed before it
# looks — so `Pad ` is reachable and `Pad` is not.
SERVERS = [
    {
        "mcp_id": "mcp-alpha",
        "name": "Alpha",
        "description": "Alpha server",
        "transport": "stdio",
        "target": "cmd /a",
        "created_at": "2026-01-01T00:00:00+00:00",
        "updated_at": "2026-01-01T00:00:00+00:00",
    },
    {
        "mcp_id": "mcp-beta",
        "name": "Beta",
        "description": "",
        "transport": "sse",
        "target": "https://beta.example/mcp",
        "created_at": "2026-01-01T00:00:01+00:00",
        "updated_at": "2026-01-01T00:00:01+00:00",
    },
    {
        "mcp_id": "mcp-gamma",
        "name": "Gamma",
        "description": "Gamma server",
        "transport": "http",
        "target": "https://gamma.example/mcp",
        "created_at": "2026-01-01T00:00:02+00:00",
        "updated_at": "2026-01-01T00:00:02+00:00",
    },
    {
        "mcp_id": "mcp-pad",
        "name": "Pad ",
        "description": "",
        "transport": "stdio",
        "target": "pad",
        "created_at": "2026-01-01T00:00:03+00:00",
        "updated_at": "2026-01-01T00:00:03+00:00",
    },
]

CASES: list[dict] = [
    {
        "label": "id wins over a stale name",
        "entries": [{"mcp_id": "mcp-beta", "name": "Beta 旧名"}],
    },
    {
        "label": "name finds a server when the id is gone",
        "entries": [{"mcp_id": "mcp-gone", "name": "Gamma"}],
    },
    {"label": "no id at all, name matches", "entries": [{"name": "Alpha"}]},
    {
        "label": "a null id falls back to the name",
        "entries": [{"mcp_id": None, "name": "Alpha"}],
    },
    {
        "label": "an empty id falls back to the name",
        "entries": [{"mcp_id": "", "name": "Gamma"}],
    },
    {"label": "an unknown name becomes legacy on stdio", "entries": [{"name": "Delta"}]},
    {
        "label": "a legacy entry keeps its transport and target",
        "entries": [{"name": "Old", "transport": "sse", "target": "http://old.example"}],
    },
    {"label": "a nameless orphan is dropped", "entries": [{"mcp_id": "mcp-gone"}]},
    {"label": "a padded name still matches", "entries": [{"name": "  Beta  "}]},
    {
        "label": "non-object entries are skipped",
        "entries": ["nope", None, 7, [], {}],
    },
    {
        "label": "two entries for one server stay two ticks",
        "entries": [{"name": "Alpha"}, {"mcp_id": "mcp-alpha"}],
    },
    {
        "label": "two orphans with one name",
        "entries": [
            {"name": "Same", "transport": "sse", "target": "a"},
            {"name": "Same", "transport": "http", "target": "b"},
        ],
    },
    {"label": "a numeric name is stringified", "entries": [{"name": 42}]},
    {"label": "a zero name is falsy", "entries": [{"name": 0}]},
    {
        "label": "the id decides even when the name is another server's",
        "entries": [{"mcp_id": "mcp-alpha", "name": "Beta"}],
    },
    {
        "label": "a name only matches untrimmed",
        "entries": [{"name": "Pad "}, {"name": "Pad"}],
    },
    {"label": "an empty agent", "entries": []},
    {"label": "a null column reads as empty", "entries": None},
    {
        "label": "a legacy entry with only a name",
        "entries": [{"name": "Only", "transport": None, "target": None}],
    },
    {
        "label": "the order of the stored entries is the order of the ticks",
        "entries": [{"mcp_id": "mcp-gamma"}, {"name": "Gone"}, {"mcp_id": "mcp-alpha"}],
    },
    {
        "label": "resolve skips an id the marketplace does not have",
        "entries": [{"name": "Alpha"}],
        "selection": ["mcp-alpha", "mcp-vanished"],
    },
    {
        "label": "resolve keeps the order of the selection",
        "entries": [{"name": "Alpha"}],
        "selection": ["mcp-gamma", "mcp-alpha"],
    },
    {
        "label": "resolve drops a legacy id nobody recorded",
        "entries": [{"name": "Alpha"}],
        "selection": ["legacy::Nobody"],
    },
    {
        "label": "resolve keeps a legacy entry the marketplace never had",
        "entries": [{"name": "Gone", "transport": "http", "target": "x"}],
    },
    {
        "label": "everything unticked stores an empty list",
        "entries": [{"mcp_id": "mcp-alpha"}, {"name": "Gone"}],
        "selection": [],
    },
    {
        "label": "one orphan picked twice resolves to the last copy twice",
        "entries": [
            {"name": "Same", "transport": "sse", "target": "a"},
            {"name": "Same", "transport": "http", "target": "b"},
        ],
        "selection": ["legacy::Same", "legacy::Same"],
    },
]

HARNESS = """
import { readFileSync, writeFileSync } from "node:fs"
import { resolveMcpServers, splitAgentMcpServers } from %(module)s

const input = JSON.parse(readFileSync(process.argv[2], "utf8"))
const servers = input.servers
const results = input.cases.map((item) => {
  const agent = { mcp_servers: item.entries }
  const split = splitAgentMcpServers(agent, servers)
  const selection = item.selection === undefined ? split.selection : item.selection
  const resolved = resolveMcpServers(selection, servers, split.legacy)
  return {
    label: item.label,
    entries: item.entries,
    selection,
    legacy: split.legacy,
    split_selection: split.selection,
    resolved,
  }
})
writeFileSync(process.argv[3], JSON.stringify(results, null, 2))
"""


def run(command: list[str], **kwargs) -> subprocess.CompletedProcess:
    return subprocess.run(command, check=True, text=True, **kwargs)


def stored_text(resolved: list[dict]) -> str:
    """The column text `exclude_unset` would produce, in the model's field order.

    The route parses the body into `McpServerConfig` models, so the order is the
    model's (`name`, `transport`, `target`, `mcp_id`) no matter what order the
    browser sent the keys in, and `json.dumps` puts `", "` / `": "` between them.
    """
    ordered = []
    for entry in resolved:
        item = {
            "name": entry["name"],
            "transport": entry["transport"],
            "target": entry["target"],
        }
        if "mcp_id" in entry:
            item["mcp_id"] = entry["mcp_id"]
        ordered.append(item)
    return json.dumps(ordered, ensure_ascii=False)


def generate() -> None:
    if not MODULE.is_file():
        raise SystemExit(f"missing {MODULE}")
    with tempfile.TemporaryDirectory() as directory:
        bundle = Path(directory) / "agentMcpSelection.mjs"
        harness = Path(directory) / "harness.mjs"
        payload = Path(directory) / "input.json"
        output = Path(directory) / "output.json"
        run(
            [
                str(ESBUILD),
                str(MODULE),
                "--bundle",
                "--format=esm",
                f"--outfile={bundle}",
            ],
            cwd=WEB_ADMIN,
        )
        harness.write_text(HARNESS % {"module": json.dumps(bundle.as_uri())}, encoding="utf-8")
        payload.write_text(
            json.dumps({"servers": SERVERS, "cases": CASES}, ensure_ascii=False),
            encoding="utf-8",
        )
        run(["node", str(harness), str(payload), str(output)], cwd=WEB_ADMIN)
        results = json.loads(output.read_text(encoding="utf-8"))

    cases = []
    for item in results:
        cases.append(
            {
                "label": item["label"],
                "entries": item["entries"],
                "selection": item["selection"],
                # What the editor's check list shows after opening: marketplace
                # rows first, then the orphans with a "missing" badge.
                "split_selection": item["split_selection"],
                "legacy": item["legacy"],
                "resolved": item["resolved"],
                "stored": stored_text(item["resolved"]),
            }
        )

    OUT.write_text(
        json.dumps(
            {
                "note": "Generated by gen_mcp_selection.py from agentMcpSelection.js.",
                "legacy_prefix": "legacy::",
                "servers": SERVERS,
                "cases": cases,
            },
            ensure_ascii=False,
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    print(f"wrote {OUT} with {len(cases)} cases")


if __name__ == "__main__":
    try:
        generate()
    except subprocess.CalledProcessError as error:
        sys.exit(f"{error.cmd[0]} failed: {error}")
