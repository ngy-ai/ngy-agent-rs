"""Capture the policy payload parsers from the Python source.

The old `data/permission_rules.json` and `data/tool_denylist.json` files are no
longer part of the Rust runtime (ADR-263), but the database still validates every
deny row with the same parser. This generator therefore runs the real source
parsers over self-contained payloads instead of reading the retired data files.

Two groups are recorded:

* `permission.payload_cases` — payload text → the rules the source's parser keeps.
  Covers a bare list, a non-list `rules` value, a missing key, invalid JSON, and
  the per-entry filters (`or ""` then `.strip()` for `tool`, no strip for `target`,
  both required).
* `deny.parse_cases` — a payload → `parse_rules(payload)`. A literal or
  `{"match": ...}` on both sides, arguments as `{"field": matcher}` or
  `[{"field": ...}]`, non-string values compared in their JSON form, and a rule
  that half-parses being **dropped whole**.

`exact` marks whether the recorded `problems` can be compared character for
character. Regex errors are worded differently by Python and Rust, so those
record `problem_prefixes` instead and the Rust test compares the stable head.

Run from the repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_policies.py
"""

from __future__ import annotations

import importlib
import json
import sys
import tempfile
from pathlib import Path

# Taken from the working directory, not from this file: the file lives under a
# junction (`<repo>/rust` -> the Rust repo), so resolving it walks out of the
# repository entirely.
ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

permission_rules = importlib.import_module("agent.tools.permission_rules")
denylist_module = importlib.import_module("agent.tools.denylist")

PERMISSION_SAMPLE = json.dumps(
    {
        "rules": [
            {
                "tool": "write_file",
                "target": "E:/example/out.txt",
                "kind": "write",
                "created_at": "2026-01-02T03:04:05+00:00",
            },
            {
                "tool": "exec_command",
                "target": "git status",
                "kind": "exec",
                "created_at": "2026-01-03T04:05:06+00:00",
            },
        ]
    },
    ensure_ascii=False,
    indent=2,
)

DENY_SAMPLE = json.dumps(
    {
        "rules": [
            {
                "id": "no-rm-root",
                "tool": "exec_command",
                "args": [
                    {"field": "command", "match": "fixed", "value": "rm -rf /"}
                ],
                "reason": "Never.",
            },
            {
                "id": "no-computer",
                "tool": {"match": "regex", "pattern": "^computer_"},
                "args": [
                    {"field": "x", "match": "regex", "pattern": "a.*b"}
                ],
            },
        ]
    },
    ensure_ascii=False,
    indent=2,
)


def stable_prefix(problem: str) -> str:
    """The part of a problem the Rust side can be held to.

    `re.error` and `json.JSONDecodeError` word their message differently from the
    Rust engines, so those two families are compared up to the point where the
    wording starts. Everything else has one spelling and is compared in full.
    """
    if "invalid regex" in problem:
        start = problem.index("invalid regex")
        cut = problem.find(": ", start)
        return problem[:cut] if cut >= 0 else problem
    if "Expecting value" in problem:
        return problem[: problem.index("Expecting value")]
    return problem


def rule_payloads(store: permission_rules.PermissionRuleStore) -> list[dict[str, object]]:
    return [rule.to_payload() for rule in store.list()]


def read_permission_case(path: Path, label: str, text: str | None) -> dict[str, object]:
    """Run the real source store over one payload, using a temporary file."""
    if text is not None:
        path.write_text(text, encoding="utf-8")
    return {
        "label": label,
        "text": text,
        "rules": rule_payloads(permission_rules.PermissionRuleStore(path)),
    }


def parse_case(label: str, payload: object) -> dict[str, object]:
    rules, problems = denylist_module.parse_rules(payload)
    problems = list(problems)
    prefixes = [stable_prefix(problem) for problem in problems]
    exact = all(prefix == problem for prefix, problem in zip(prefixes, problems))
    return {
        "label": label,
        "payload": payload,
        "rules": [rule.to_payload() for rule in rules],
        "problems": problems,
        "problem_prefixes": prefixes,
        "exact": exact,
    }


def permission_cases(tmp: Path) -> list[dict[str, object]]:
    sample = PERMISSION_SAMPLE
    sample_payload = json.loads(sample)
    cases = [
        read_permission_case(tmp / "p00.json", "sample payload", sample),
        read_permission_case(
            tmp / "p01.json",
            "bare list",
            json.dumps(sample_payload["rules"], ensure_ascii=False),
        ),
        read_permission_case(tmp / "p02.json", "rules is not a list", '{"rules": {"a": 1}}'),
        read_permission_case(tmp / "p03.json", "no rules key", '{"version": 2}'),
        read_permission_case(tmp / "p04.json", "invalid json", '{"rules": [',),
        read_permission_case(tmp / "p05.json", "json is a number", "42"),
        read_permission_case(
            tmp / "p06.json",
            "entries are filtered",
            json.dumps(
                {
                    "rules": [
                        "not an object",
                        None,
                        {"target": "/tmp/a"},
                        {"tool": "write_file"},
                        {"tool": "", "target": "/tmp/b"},
                        {"tool": "   ", "target": "/tmp/c"},
                        {"tool": 0, "target": "/tmp/d"},
                        {"tool": False, "target": "/tmp/e"},
                        {"tool": 123, "target": 456},
                        {"tool": True, "target": "  padded  "},
                        {"tool": " write_file ", "target": "E:/x.py", "kind": 7},
                        {"tool": "write_file", "target": "E:/y.py", "kind": None,
                         "created_at": 5},
                        {"tool": "write_file", "target": "E:/z.py", "extra": "ignored"},
                    ]
                },
                ensure_ascii=False,
            ),
        ),
    ]
    return cases


def deny_parse_cases() -> list[dict[str, object]]:
    sample_payload = json.loads(DENY_SAMPLE)
    payloads: list[tuple[str, object]] = [
        ("sample payload", sample_payload),
        ("bare list", [{"id": "a", "tool": "exec_command"}]),
        ("rules is not a list", {"rules": "nope"}),
        ("payload is not a list", 42),
        ("payload is null", None),
        ("rule is not an object", [5]),
        ("rule is null", [None]),
        ("missing tool", [{"id": "a"}]),
        ("tool is null", [{"tool": None}]),
        ("tool is an empty string", [{"tool": ""}]),
        ("tool is a list", [{"tool": ["exec_command"]}]),
        ("tool is a number", [{"tool": 30}]),
        ("tool is a boolean", [{"tool": True}]),
        ("fixed without a value", [{"tool": {"match": "fixed"}}]),
        ("fixed value is an object", [{"tool": {"match": "fixed", "value": {"a": 1}}}]),
        ("fixed value is null", [{"tool": {"match": "fixed", "value": None}}]),
        ("fixed value is empty", [{"tool": {"match": "fixed", "value": ""}}]),
        ("fixed value is zero", [{"tool": {"match": "fixed", "value": 0}}]),
        ("regex without a pattern", [{"tool": {"match": "regex"}}]),
        ("regex pattern is empty", [{"tool": {"match": "regex", "pattern": ""}}]),
        ("regex pattern is not a string", [{"tool": {"match": "regex", "pattern": 5}}]),
        ("regex pattern is invalid", [{"tool": {"match": "regex", "pattern": "(("}}]),
        ("regex with a lookbehind", [{"tool": {"match": "regex", "pattern": "(?<=x)y"}}]),
        ("match kind is unknown", [{"tool": {"match": "glob", "pattern": "x"}}]),
        ("match kind is in capitals", [{"tool": {"match": "REGEX", "pattern": "x"}}]),
        ("match kind is empty", [{"tool": {"match": "", "value": "x"}}]),
        ("unknown key in the spec", [{"tool": {"value": "x", "extra": 1}}]),
        ("args as a mapping", [{"tool": "exec_command", "args": {"command": "rm -rf /"}}]),
        ("args with a literal number", [{"tool": "exec_command", "args": {"timeout": 30}}]),
        ("args with a literal list",
         [{"tool": "web_fetch", "args": {"urls": ["https://example.com"]}}]),
        ("args with a literal boolean", [{"tool": "x", "args": {"flag": True}}]),
        ("args with a matcher object",
         [{"tool": "exec_command",
           "args": {"command": {"match": "regex", "pattern": "git\\s+push"}}}]),
        ("args as a list with a number",
         [{"tool": "x", "args": [{"field": "timeout", "match": "fixed", "value": 30}]}]),
        ("args item without a field",
         [{"tool": "x", "args": [{"match": "fixed", "value": "y"}]}]),
        ("args item with a blank field",
         [{"tool": "x", "args": [{"field": "   ", "value": "y"}]}]),
        ("args item with an empty field name",
         [{"tool": "x", "args": {"": "y"}}]),
        ("args of the wrong type", [{"tool": "x", "args": "y"}]),
        ("args null", [{"tool": "x", "args": None}]),
        ("one argument half-parsed drops the rule",
         [{"tool": "x", "args": [{"field": "a", "value": "b"}, {"field": "c", "value": ""}]}]),
        ("id missing", [{"tool": "x"}]),
        ("id padded", [{"id": "  named  ", "tool": "x"}]),
        ("id empty", [{"id": "", "tool": "x"}]),
        ("id is zero", [{"id": 0, "tool": "x"}]),
        ("id is a number", [{"id": 5, "tool": "x"}]),
        ("reason padded", [{"id": "a", "tool": "x", "reason": "  why  "}]),
        ("reason empty", [{"id": "a", "tool": "x", "reason": ""}]),
        ("reason missing", [{"id": "a", "tool": "x"}]),
        ("extra keys are ignored", [{"id": "a", "tool": "x", "extra": {"deep": 1}}]),
        ("second rule is bad, first is kept",
         [{"id": "a", "tool": "x"}, {"id": "b", "tool": {"match": "regex"}}]),
    ]
    return [parse_case(label, payload) for label, payload in payloads]


def main() -> int:
    with tempfile.TemporaryDirectory() as raw:
        tmp = Path(raw)
        fixture = {
            "_source": {
                "permission": "agent/tools/permission_rules.py",
                "denylist": "agent/tools/denylist.py",
                "routes": "routes/admin_api.py",
            },
            "permission": {
                "payload_cases": permission_cases(tmp),
            },
            "deny": {
                "parse_cases": deny_parse_cases(),
            },
        }

    out = Path(__file__).resolve().parent / "policies.json"
    out.write_text(json.dumps(fixture, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"wrote {out}")
    print("permission payload cases:", len(fixture["permission"]["payload_cases"]))
    print("deny parse cases:", len(fixture["deny"]["parse_cases"]))
    for case in fixture["deny"]["parse_cases"]:
        if not case["exact"]:
            print("  approximate:", case["label"], case["problems"])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
