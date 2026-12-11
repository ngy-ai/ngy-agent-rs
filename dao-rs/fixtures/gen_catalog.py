"""Turn `fixtures/tools.json` into `src/catalog.rs`.

The catalog has no table to query, so it is carried as a constant. Generating it
from the dumped fixture keeps the constant mechanical: every string in it arrived
from the real registry, and nothing is retyped by hand.

Run from the repository root (after `dump_tools.py`):

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_catalog.py
"""

from __future__ import annotations

import json
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE.parent / "src" / "catalog.rs"

HEADER = '''//! The tool catalog, mirroring `agent/tools/catalog.py`.
//!
//! Tools are built in code (`_BUILDERS` in the Python catalog) — there is no
//! table — so a port that wants to show them has to carry a copy. This file is
//! **generated**: `fixtures/dump_tools.py` records what the real registry answers
//! and `fixtures/gen_catalog.py` writes it out. Editing it by hand would only
//! break the test that compares it back to that fixture.
//!
//! ADR-015 said `TOOL_NAMES` would become a real catalog once the tools page
//! arrived. This is that catalog.
//!
//! Both descriptions are carried because the page searches both: `description` is
//! the registry's English text, `description_zh` its translation (ADR-046). The
//! `agent_ids` list is `GET /api/tools`'s own join — ids, not names.

use crate::Agent;

/// One tool as the admin page shows it.
pub struct ToolSpec {
    pub name: &'static str,
    /// The registry's own text, English. The page shows it when the language
    /// toggle is on, and always searches it.
    pub description: &'static str,
    /// The `zh-CN` translation, empty when the tool carries none. Shown by default
    /// and searched alongside the English text — both languages, always.
    pub description_zh: &'static str,
    /// `none` / `read` / `write` / `exec` / `computer` / `vault`.
    pub permission: &'static str,
    /// Answers a confirmation dialog may offer; empty when the tool never asks.
    pub scopes: &'static [&'static str],
    /// `file` / `network` / `shell` / `computer` / `compute` / `interaction` /
    /// `task` / `other`. The page groups by this, in this order.
    pub category: &'static str,
    pub has_preview: bool,
    /// Implementing file in the Python tree.
    pub source: &'static str,
    /// `parameters.properties`' names, in the order the schema declares them —
    /// `Object.keys(selectedTool?.parameters?.properties || {})` in
    /// `DenyListManager.jsx`, which is what the blacklist form's argument picker
    /// offers (ADR-047). Types and descriptions belong to a detail view that does
    /// not exist yet, so they are not carried here.
    pub parameters: &'static [&'static str],
    /// Ids of the agents whose configuration enables this tool — the join
    /// `GET /api/tools` performs, with `tool_names == None` meaning all of them.
    pub agent_ids: &'static [&'static str],
}

impl ToolSpec {
    /// The list page's arity column. Derived rather than stored: a count that
    /// travels beside the names can disagree with them, and the names are what the
    /// blacklist form offers.
    pub fn parameter_count(&self) -> usize {
        self.parameters.len()
    }

    /// `ToolRow`'s rule from `ToolManager.jsx`: the translation replaces the
    /// English description unless the toggle asks for English — never a mix. A
    /// tool without a translation falls back to the English text either way.
    pub fn shown_description(&self, show_english: bool) -> &'static str {
        if show_english || self.description_zh.is_empty() {
            self.description
        } else {
            self.description_zh
        }
    }

    /// `_agent_uses` from `routes/tool_api.py`: `tool_names == None` is every
    /// registered tool; an explicit list is exactly that list, so an empty one
    /// means no tools.
    pub fn enabled_by(&self, agent: &Agent) -> bool {
        match &agent.tool_names {
            None => true,
            Some(names) => names.iter().any(|name| name == self.name),
        }
    }
}
'''


def rust_str(value: str) -> str:
    escaped = (
        value.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\n", "\\n")
        .replace("\r", "\\r")
        .replace("\t", "\\t")
    )
    return f'"{escaped}"'


def scopes(values: list[str]) -> str:
    if not values:
        return "&[]"
    return "&[" + ", ".join(rust_str(value) for value in values) + "]"


def agent_ids(values: list[str]) -> str:
    """The one list that can be long enough for rustfmt to want it broken up.

    A tool enabled by every agent carries four ids, one of them a uuid; that does
    not fit on the row.
    """
    if not values:
        return "&[]"
    one = "&[" + ", ".join(rust_str(value) for value in values) + "]"
    # rustfmt's `array_width` heuristic is 60% of 100, not the full line width.
    if len(one) <= 60:
        return one
    inner = "\n".join(f"            {rust_str(value)}," for value in values)
    return "&[\n" + inner + "\n        ]"


def parameter_names(tool: dict) -> str:
    """The schema's property names, in declaration order."""
    names = list(((tool.get("parameters") or {}).get("properties") or {}))
    return scopes(names)


def entry(tool: dict) -> str:
    return f"""    ToolSpec {{
        name: {rust_str(tool['name'])},
        description: {rust_str(tool['description_en'])},
        description_zh: {rust_str(tool['description_zh'])},
        permission: {rust_str(tool['permission'])},
        scopes: {scopes(tool['scopes'])},
        category: {rust_str(tool['category'])},
        has_preview: {str(tool['has_preview']).lower()},
        source: {rust_str(tool['source'])},
        parameters: {parameter_names(tool)},
        agent_ids: {agent_ids(tool['agent_ids'])},
    }},
"""


def main() -> int:
    payload = json.loads((HERE / "tools.json").read_text(encoding="utf-8"))
    tools = payload["tools"]
    parts = [
        HEADER,
        f"\n/// Every registered tool, in registry order.\npub static TOOLS: [ToolSpec; {len(tools)}] = [\n",
    ]
    parts.extend(entry(tool) for tool in tools)
    parts.append("];\n\n")
    parts.append(
        "pub fn tool_count() -> usize {\n    TOOLS.len()\n}\n"
    )
    OUT.write_text("".join(parts), encoding="utf-8")
    # Then hand the layout to rustfmt. A generated file has to survive
    # `cargo fmt --check` like any other, and guessing its array-width heuristic from
    # Python got the boundary wrong twice (`write_stdin` stays on one line, `edit_file`
    # does not) — so the tool that owns the rule runs it.
    layout = subprocess.run(
        ["rustfmt", "--edition", "2024", str(OUT)], capture_output=True, text=True
    )
    if layout.returncode != 0:
        raise SystemExit(f"rustfmt failed on {OUT}: {layout.stderr}")
    # rustfmt writes LF, and this file has been CRLF since Python's text mode wrote it.
    # Normalising back keeps a regeneration diff to the content that actually changed,
    # instead of replacing every line of a 500-line table.
    OUT.write_bytes(OUT.read_bytes().replace(b"\n", b"\r\n"))
    print(f"wrote {OUT.relative_to(HERE.parent)}: {len(tools)} tools")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
