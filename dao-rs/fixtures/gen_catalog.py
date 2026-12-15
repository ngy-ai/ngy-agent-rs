"""Turn `fixtures/tools.json` into the `src/catalog/` module.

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
OUT = HERE.parent / "src" / "catalog"

HEADER = '''//! The tool catalog, mirroring `agent/tools/catalog.py`.
//!
//! Tools are built in code (`_BUILDERS` in the Python catalog) — there is no
//! table — so a port that wants to show them has to carry a copy. This file is
//! **generated**: `fixtures/dump_tools.py` records what the real registry answers
//! and `fixtures/gen_catalog.py` writes it out. Editing it by hand would only
//! break the test that compares it back to that fixture.
//!
//! It is a directory rather than one file for the reason the size rule gives: 32
//! tools are 1200 lines, and nobody reads a table that long. One file per category,
//! with `TOOLS` in registry order here — the split follows how the page groups them,
//! so a tool moves no further than its own category.
//!
//! ADR-015 said `TOOL_NAMES` would become a real catalog once the tools page
//! arrived. This is that catalog.
//!
//! Both descriptions are carried because the page searches both: `description` is
//! the registry's English text, `description_zh` its translation (ADR-046). The
//! `agent_ids` list is `GET /api/tools`'s own join — ids, not names.
//!
//! Each argument carries its name, type, description, required flag, starting
//! value and allowed values: the detail view uses the first four, while the test
//! form (`initialValues` / `ParameterInput`) uses the last two (ADR-101). The
//! starting value is already the form string `initialValues` produces, not the
//! raw schema value, so the window does not repeat JavaScript's coercion rules.
//!
//! `ToolSpec.permission` is also what the test route keys on: a non-`none` tool
//! is confirmed by the window before its test runs, because a test bypasses the
//! runtime's permission broker.

use crate::Agent;

/// One argument of a tool's schema, as `normalizeParameters` (`AgentDetail.jsx`)
/// normalizes it — the shape the detail view prints and the test form edits.
pub struct ToolParam {
    pub name: &'static str,
    /// The schema's `type`. A list is joined with `" | "`, a missing one is `"any"`:
    /// both fallbacks are `normalizeParameters`' own. Neither occurs in the registry
    /// (all 115 arguments write one type), so they are kept for the rule, not for a
    /// row.
    pub ty: &'static str,
    /// Whether the schema lists this argument under `required`; the detail view
    /// prints a badge for it and `buildArguments` refuses an empty value.
    pub required: bool,
    /// The schema's own text, English. No argument in the registry has a `zh-CN`
    /// translation, so this is the only language there is to show.
    pub description: &'static str,
    /// The schema's `default` as the form string `initialValues` starts from
    /// (`"true"`, `"navigate"`, JSON for an object default), `None` when the schema
    /// has no default or its default is `null`.
    pub default_value: Option<&'static str>,
    /// The schema's `enum` values as strings (`normalizeParameters` maps every
    /// value through `String`); empty when the schema declares no `enum`.
    pub options: &'static [&'static str],
}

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
    /// `parameters.properties`, in the order the schema declares them. One list for
    /// two readers: the blacklist form's argument picker offers the names
    /// (`Object.keys(...)` in `DenyListManager.jsx`, ADR-047) and the detail view
    /// prints the rest of each argument (ADR-048). Two parallel lists would be one
    /// more place for a name and its type to disagree.
    pub params: &'static [ToolParam],
    /// `parameters` itself, printed when a tool declares a schema but no properties:
    /// `ToolDetailBody` shows the raw JSON in that case. `None` is the other branch —
    /// no schema at all, which the view answers with "该工具没有参数".
    pub empty_schema_json: Option<&'static str>,
    /// Ids of the agents whose configuration enables this tool — the join
    /// `GET /api/tools` performs, with `tool_names == None` meaning all of them.
    pub agent_ids: &'static [&'static str],
}

impl ToolSpec {
    /// The list page's arity column. Derived rather than stored: a count that
    /// travels beside the names can disagree with them, and the names are what the
    /// blacklist form offers.
    pub fn parameter_count(&self) -> usize {
        self.params.len()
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


def param_type(schema: dict) -> str:
    """`normalizeParameters`' type: a list joined, a missing one "any"."""
    declared = schema.get("type")
    if isinstance(declared, list):
        return " | ".join(declared)
    return declared or "any"


def js_string(value) -> str:
    """JavaScript's ``String(value)`` for the JSON scalar/enum values a schema holds."""
    if value is True:
        return "true"
    if value is False:
        return "false"
    if isinstance(value, (dict, list)):
        return json.dumps(value, ensure_ascii=False, separators=(",", ":"))
    return str(value)


def param_default(schema: dict) -> str:
    """`initialValues`' preset for one argument: `None` when absent or null."""
    preset = schema.get("default")
    if preset is None:
        return "None"
    return f"Some({rust_str(js_string(preset))})"


def param_options(schema: dict) -> str:
    """`normalizeParameters`' options: every `enum` value through `String`."""
    declared = schema.get("enum")
    if not isinstance(declared, list) or not declared:
        return "&[]"
    one = "&[" + ", ".join(rust_str(js_string(value)) for value in declared) + "]"
    if len(one) <= 60:
        return one
    inner = "\n".join(f"                {rust_str(js_string(value))}," for value in declared)
    return "&[\n" + inner + "\n            ]"


def params(tool: dict) -> str:
    """The schema's properties, in declaration order, with what the dialog reads."""
    parameters = tool.get("parameters") or {}
    properties = parameters.get("properties") or {}
    required = parameters.get("required") or []
    if not properties:
        return "&[]"
    rows = "\n".join(
        f"            ToolParam {{ name: {rust_str(name)}, ty: {rust_str(param_type(schema))}, "
        f"required: {str(name in required).lower()}, "
        f"description: {rust_str(schema.get('description') or '')}, "
        f"default_value: {param_default(schema)}, "
        f"options: {param_options(schema)} }},"
        for name, schema in properties.items()
    )
    return "&[\n" + rows + "\n        ]"


def empty_schema_json(tool: dict) -> str:
    """The raw schema, for the one shape the dialog prints instead of a table.

    `ToolDetailBody` prints `JSON.stringify(tool.parameters, null, 2)` when a tool
    declares a schema with no properties. Two-space indent on both sides; the test
    compares this string to node's own.
    """
    parameters = tool.get("parameters")
    if not parameters or (parameters.get("properties") or {}):
        return "None"
    text = json.dumps(parameters, indent=2, ensure_ascii=False)
    return f"Some({rust_str(text)})"


def const_name(tool_name: str) -> str:
    """The const that carries one tool, named after it: `web_search` → `WEB_SEARCH`."""
    return tool_name.upper()


def entry(tool: dict) -> str:
    return f"""pub(super) const {const_name(tool['name'])}: ToolSpec = ToolSpec {{
    name: {rust_str(tool['name'])},
    description: {rust_str(tool['description_en'])},
    description_zh: {rust_str(tool['description_zh'])},
    permission: {rust_str(tool['permission'])},
    scopes: {scopes(tool['scopes'])},
    category: {rust_str(tool['category'])},
    has_preview: {str(tool['has_preview']).lower()},
    source: {rust_str(tool['source'])},
    params: {params(tool)},
    empty_schema_json: {empty_schema_json(tool)},
    agent_ids: {agent_ids(tool['agent_ids'])},
}};
"""


def main() -> int:
    payload = json.loads((HERE / "tools.json").read_text(encoding="utf-8"))
    tools = payload["tools"]

    # One file per category, because a single table of 32 tools is 1200 lines and the
    # size rule applies to generated files too. The page groups by category and the
    # registry lists them in that order anyway, so the split follows the data rather
    # than cutting the array at a line count.
    grouped: dict[str, list[dict]] = {}
    for tool in tools:
        grouped.setdefault(tool["category"], []).append(tool)
    categories = list(grouped)

    OUT.mkdir(exist_ok=True)
    for category, members in grouped.items():
        text = (
            f"//! The `{category}` tools, in registry order: `{', '.join('`' + t['name'] + '`' for t in members)}`.\n"
            "\n"
            "use super::{ToolParam, ToolSpec};\n\n"
            + "\n".join(entry(tool) for tool in members)
        )
        (OUT / f"{category}.rs").write_text(text, encoding="utf-8")

    parts = [
        HEADER,
        "\n" + "\n".join(f"mod {category};" for category in categories) + "\n",
        f"\n/// Every registered tool, in registry order.\npub static TOOLS: [ToolSpec; {len(tools)}] = [\n",
    ]
    # Registry order, not category order: the array is what the page lists, and the
    # files only decide where each entry is written down.
    for tool in tools:
        parts.append(f"    {tool['category']}::{const_name(tool['name'])},\n")
    parts.append("];\n\n")
    parts.append("pub fn tool_count() -> usize {\n    TOOLS.len()\n}\n")
    (OUT / "mod.rs").write_text("".join(parts), encoding="utf-8")

    # Then hand the layout to rustfmt. A generated file has to survive
    # `cargo fmt --check` like any other, and guessing its array-width heuristic from
    # Python got the boundary wrong twice (`write_stdin` stays on one line, `edit_file`
    # does not) — so the tool that owns the rule runs it.
    layout = subprocess.run(
        ["rustfmt", "--edition", "2024", *[str(p) for p in OUT.glob("*.rs")]],
        capture_output=True,
        text=True,
    )
    if layout.returncode != 0:
        raise SystemExit(f"rustfmt failed on {OUT}: {layout.stderr}")
    # rustfmt writes LF, and these files have been CRLF since Python's text mode wrote
    # them. Normalising back keeps a regeneration diff to the content that actually
    # changed, instead of replacing every line of a 1200-line table.
    for path in OUT.glob("*.rs"):
        path.write_bytes(path.read_bytes().replace(b"\n", b"\r\n"))
    print(f"wrote {OUT.relative_to(HERE.parent)}/: {len(tools)} tools in {len(categories)} files")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
