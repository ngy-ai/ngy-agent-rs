"""Dump what the whitelist and blacklist **writes** accept, reject and leave behind.

`gen_policies.py` pins the read side of these two pages. This half is about the two
pairs of endpoints that rewrite the files, and the layers each one has:

* **The request schema** — `PermissionRuleRequest` wants `tool` and `target` at
  least one character; `DenyRuleRequest` wants `tool` at least one character and
  every `args[].field` too. These are 422s and never reach the route, which is why
  "unknown id + empty body" style mistakes are pinned by status rather than by text.
* **The route** (`routes/admin_api.py`) — `_deny_spec`/`_build_deny_rule` turn the
  flat form into a rule **through the parser the running tasks use**, so an unknown
  match kind, an empty value, or a broken regex is a 400 with a sentence the page
  prints verbatim. A remove that finds nothing is a 404.
* **The stores** — `PermissionRuleStore.add` keeps an existing pair instead of
  duplicating it, `_write` rewrites the whole file, and `ToolDenyList.add` writes
  back only the rules that **parsed**, so a rule the reader dropped disappears.

Every case sends a real HTTP request through a `TestClient` built around the real
router, with `state.permission_rule_store` and `state.denylist_store` pointed at a
per-case temporary file. Each entry records the status, the response or the error
detail, the file as it stands afterwards, and what a **fresh** store reads back —
the last one being the check that the response and the file agree.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/crates/policy-rs/fixtures/gen_policy_write.py
"""

from __future__ import annotations

import importlib
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path
from typing import Any

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi import FastAPI  # noqa: E402
from fastapi.testclient import TestClient  # noqa: E402

import dao.base  # noqa: E402

PERMISSION_SEED = """{
  "rules": [
    {"tool": "write_file", "target": "E:/old.py", "kind": "write", "created_at": "2026-01-02T03:04:05+00:00"},
    {"tool": "exec_command", "target": "git status", "kind": "exec", "created_at": "2026-01-03T04:05:06+00:00"}
  ]
}
"""

PERMISSION_DUPLICATE_SEED = """{
  "rules": [
    {"tool": "exec_command", "target": "git status", "kind": "exec", "created_at": "2020-05-06T07:08:09+00:00"}
  ]
}
"""

DENY_SEED = """{
  "rules": [
    {"id": "no-rm-root", "tool": "exec_command", "args": [{"field": "command", "match": "fixed", "value": "rm -rf /"}], "reason": "Never."},
    {"id": "no-computer", "tool": {"match": "regex", "pattern": "^computer_"}}
  ]
}
"""

DENY_BAD_SEED = """{
  "rules": [
    {"id": "ok", "tool": "exec_command"},
    {"id": "bad", "tool": {"match": "regex", "pattern": "(("}}
  ]
}
"""

# `action` is "add" or "remove"; `seed` is the file text before the request (None
# means "no file"). The permission cases post `tool`/`target`; the deny ones post
# the flat form the management page builds.
CASES: list[dict[str, Any]] = [
    # ------------------------------------------------------- permission add
    {
        "kind": "permission",
        "action": "add",
        "label": "add to a missing file",
        "seed": None,
        "body": {"tool": "write_file", "target": "E:/new.py"},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "tool is stripped, target is not",
        "seed": PERMISSION_SEED,
        "body": {"tool": "  write_file  ", "target": "  E:/kept.py  "},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "a pair already approved keeps its timestamp",
        "seed": PERMISSION_DUPLICATE_SEED,
        "body": {"tool": "exec_command", "target": "git status"},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "empty tool",
        "seed": PERMISSION_SEED,
        "body": {"tool": "", "target": "E:/x.py"},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "empty target",
        "seed": PERMISSION_SEED,
        "body": {"tool": "write_file", "target": ""},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "tool is only spaces",
        "seed": PERMISSION_SEED,
        "body": {"tool": "   ", "target": "E:/x.py"},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "missing target field",
        "seed": PERMISSION_SEED,
        "body": {"tool": "write_file"},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "corrupt file is rewritten from scratch",
        "seed": '{"rules": [',
        "body": {"tool": "write_file", "target": "E:/x.py"},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "bare list is kept",
        "seed": '[{"tool": "write_file", "target": "E:/a.py", "kind": "write", "created_at": "2026-01-01T00:00:00+00:00"}]',
        "body": {"tool": "exec_command", "target": "pytest"},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "an entry with no tool is dropped by the rewrite",
        "seed": '{"rules": [{"tool": "", "target": "E:/gone.py"}, {"tool": "write_file", "target": "E:/stay.py"}]}',
        "body": {"tool": "exec_command", "target": "pytest"},
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "unicode target, quotes, backslash and newline",
        "seed": None,
        "body": {
            "tool": "write_file",
            "target": 'E:/项目/"引号".py\n第二行\t制表\\反斜杠',
        },
    },
    {
        "kind": "permission",
        "action": "add",
        "label": "control character 0x7f stays raw",
        "seed": None,
        "body": {"tool": "write_file", "target": "E:/a\u007fb.py"},
    },
    # ---------------------------------------------------- permission remove
    {
        "kind": "permission",
        "action": "remove",
        "label": "remove an existing pair",
        "seed": PERMISSION_SEED,
        "query": {"tool": "exec_command", "target": "git status"},
    },
    {
        "kind": "permission",
        "action": "remove",
        "label": "remove a pair that is not there",
        "seed": PERMISSION_SEED,
        "query": {"tool": "exec_command", "target": "git push"},
    },
    {
        "kind": "permission",
        "action": "remove",
        "label": "the tool is not stripped on the way in",
        "seed": PERMISSION_SEED,
        "query": {"tool": " exec_command ", "target": "git status"},
    },
    {
        "kind": "permission",
        "action": "remove",
        "label": "the target is not stripped either",
        "seed": PERMISSION_SEED,
        "query": {"tool": "exec_command", "target": " git status"},
    },
    {
        "kind": "permission",
        "action": "remove",
        "label": "empty tool",
        "seed": PERMISSION_SEED,
        "query": {"tool": "", "target": "git status"},
    },
    {
        "kind": "permission",
        "action": "remove",
        "label": "empty target",
        "seed": PERMISSION_SEED,
        "query": {"tool": "exec_command", "target": ""},
    },
    {
        "kind": "permission",
        "action": "remove",
        "label": "duplicate entries all go",
        "seed": '{"rules": [{"tool": "t", "target": "x"}, {"tool": "t", "target": "x"}, {"tool": "t", "target": "y"}]}',
        "query": {"tool": "t", "target": "x"},
    },
    {
        "kind": "permission",
        "action": "remove",
        "label": "removing from a corrupt file is a 404 and leaves it alone",
        "seed": '{"rules": [',
        "query": {"tool": "t", "target": "x"},
    },
    # ------------------------------------------------------------ deny add
    {
        "kind": "deny",
        "action": "add",
        "label": "whole tool, id invented",
        "seed": DENY_SEED,
        "body": {"tool": "computer_click"},
        "id_generated": True,
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "explicit id is stripped",
        "seed": DENY_SEED,
        "body": {"id": "  no-push  ", "tool": "exec_command"},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "regex tool matcher",
        "seed": DENY_SEED,
        "body": {"id": "no-computer-2", "tool": "^computer_", "tool_match": "regex"},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "two argument conditions, one regex",
        "seed": DENY_SEED,
        "body": {
            "id": "no-force-push",
            "tool": "exec_command",
            "args": [
                {"field": "command", "match": "regex", "value": "git\\s+push\\b.*(--force|-f\\b)"},
                {"field": " cwd ", "match": "fixed", "value": "E:/repo"},
            ],
            "reason": "  Force-pushing rewrites shared history.  ",
        },
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "the argument value keeps its spaces",
        "seed": None,
        "body": {
            "id": "spaced",
            "tool": "exec_command",
            "args": [{"field": "command", "value": " rm -rf / "}],
        },
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "unknown match kind on the tool",
        "seed": DENY_SEED,
        "body": {"id": "x", "tool": "exec", "tool_match": "Fnord"},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "unknown match kind on an argument",
        "seed": DENY_SEED,
        "body": {
            "id": "x",
            "tool": "exec_command",
            "args": [{"field": "command", "match": "glob", "value": "*"}],
        },
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "empty argument value",
        "seed": DENY_SEED,
        "body": {"id": "x", "tool": "exec_command", "args": [{"field": "command", "value": ""}]},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "argument value is only spaces",
        "seed": DENY_SEED,
        "body": {"id": "x", "tool": "exec_command", "args": [{"field": "command", "value": "  "}]},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "tool is only spaces",
        "seed": DENY_SEED,
        "body": {"id": "x", "tool": "   "},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "empty tool",
        "seed": DENY_SEED,
        "body": {"id": "x", "tool": ""},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "empty argument field",
        "seed": DENY_SEED,
        "body": {"id": "x", "tool": "exec", "args": [{"field": "", "value": "1"}]},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "argument field is only spaces",
        "seed": DENY_SEED,
        "body": {"id": "x", "tool": "exec_command", "args": [{"field": "  ", "value": "1"}]},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "broken regex",
        "seed": DENY_SEED,
        "body": {"id": "x", "tool": "exec_command", "args": [{"field": "command", "match": "regex", "value": "(("}]},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "same id replaces, and moves to the end",
        "seed": DENY_SEED,
        "body": {"id": "no-rm-root", "tool": "exec_command", "args": [{"field": "command", "value": "rm -rf /tmp"}]},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "a rule that did not parse is dropped by the rewrite",
        "seed": DENY_BAD_SEED,
        "body": {"id": "new-one", "tool": "exec_command"},
    },
    {
        "kind": "deny",
        "action": "add",
        "label": "unicode value and pattern",
        "seed": None,
        "body": {
            "id": "unicode",
            "tool": "write_file",
            "args": [
                {"field": "path", "value": "E:/中文/文件.py"},
                {"field": "content", "match": "regex", "value": "秘钥|password"},
            ],
        },
    },
    # --------------------------------------------------------- deny remove
    {
        "kind": "deny",
        "action": "remove",
        "label": "remove an existing rule",
        "seed": DENY_SEED,
        "query": {"id": "no-computer"},
    },
    {
        "kind": "deny",
        "action": "remove",
        "label": "the id is stripped",
        "seed": DENY_SEED,
        "query": {"id": "  no-rm-root  "},
    },
    {
        "kind": "deny",
        "action": "remove",
        "label": "no such rule",
        "seed": DENY_SEED,
        "query": {"id": "nope"},
    },
    {
        "kind": "deny",
        "action": "remove",
        "label": "empty id",
        "seed": DENY_SEED,
        "query": {"id": ""},
    },
    {
        "kind": "deny",
        "action": "remove",
        "label": "missing id parameter",
        "seed": DENY_SEED,
        "query": {},
    },
    {
        "kind": "deny",
        "action": "remove",
        "label": "removing from a corrupt file is a 404 and leaves it alone",
        "seed": '{"rules": [',
        "query": {"id": "anything"},
    },
]


def detail_of(response: Any) -> Any:
    """The error body flattened to what a page would show."""
    try:
        detail = response.json().get("detail")
    except ValueError:
        return response.text
    if isinstance(detail, list):
        return [item.get("msg") for item in detail if isinstance(item, dict)]
    return detail


def stable_prefix(detail: Any) -> Any:
    """The part of a 400 sentence the Rust side can be held to.

    A broken regex is the only one: `re.error` and `fancy-regex` describe the same
    failure in different words, so the comparison stops right after `invalid regex
    <pattern>`. Everything else is one sentence and is compared in full.
    """
    if not isinstance(detail, str) or "invalid regex" not in detail:
        return detail
    start = detail.index("invalid regex")
    cut = detail.find(": ", start)
    return detail[:cut] if cut >= 0 else detail


def main() -> int:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        # `commons.state` builds a store at import; point it at a copy so a case
        # that touches the database cannot touch the real one.
        copy = Path(tmp) / "monitor_tasks.db"
        shutil.copyfile(ROOT / "monitor_tasks.db", copy)
        dao.base.TASK_DB_PATH = copy

        admin_api = importlib.import_module("routes.admin_api")
        state_module = importlib.import_module("commons.state")
        permission_rules = importlib.import_module("agent.tools.permission_rules")
        denylist_module = importlib.import_module("agent.tools.denylist")

        app = FastAPI()
        app.include_router(admin_api.router)
        client = TestClient(app)

        # The two override variables would beat the stores under test on any path
        # that resolves a file, so they are cleared rather than trusted.
        for name in (permission_rules.RULE_FILE_ENV, denylist_module.DENYLIST_ENV):
            os.environ.pop(name, None)

        entries: list[dict[str, Any]] = []
        with client:
            for index, case in enumerate(CASES):
                place = Path(tmp) / f"case{index}"
                place.mkdir()
                permission_path = place / "permission_rules.json"
                deny_path = place / "tool_denylist.json"
                seed = case.get("seed")
                target_path = permission_path if case["kind"] == "permission" else deny_path
                if seed is not None:
                    target_path.write_text(seed, encoding="utf-8")

                state_module.permission_rule_store = permission_rules.PermissionRuleStore(
                    permission_path
                )
                state_module.denylist_store = denylist_module.ToolDenyList(deny_path)

                if case["action"] == "add":
                    url = (
                        "/api/admin/permission-rules"
                        if case["kind"] == "permission"
                        else "/api/admin/denylist"
                    )
                    response = client.post(url, json=case["body"])
                else:
                    url = (
                        "/api/admin/permission-rules"
                        if case["kind"] == "permission"
                        else "/api/admin/denylist"
                    )
                    response = client.delete(url, params=case.get("query") or {})

                entry: dict[str, Any] = {
                    "kind": case["kind"],
                    "action": case["action"],
                    "label": case["label"],
                    "seed": seed,
                    "body": case.get("body"),
                    "query": case.get("query"),
                    "id_generated": bool(case.get("id_generated", False)),
                    "status": response.status_code,
                }
                if response.status_code == 200:
                    entry["response"] = response.json()
                else:
                    entry["detail"] = detail_of(response)
                    entry["detail_prefix"] = stable_prefix(entry["detail"])
                    entry["detail_exact"] = entry["detail_prefix"] == entry["detail"]

                entry["file_text"] = (
                    target_path.read_text(encoding="utf-8") if target_path.exists() else None
                )
                fresh_permission = permission_rules.PermissionRuleStore(permission_path)
                fresh_deny = denylist_module.ToolDenyList(deny_path)
                entry["rules"] = [rule.to_payload() for rule in fresh_permission.list()]
                entry["deny_rules"] = [rule.to_payload() for rule in fresh_deny.list()]
                entry["problems"] = [
                    problem.replace(deny_path.as_posix(), "<path>")
                    for problem in fresh_deny.problems
                ]

                # An invented id is random on both sides: only its shape is
                # comparable, so it is replaced by a marker wherever it appears.
                if case.get("id_generated") and response.status_code == 200:
                    generated = entry["response"].get("id")
                    entry["generated_id"] = generated
                    entry["response"]["id"] = "<generated>"
                    if entry["file_text"]:
                        entry["file_text"] = entry["file_text"].replace(
                            json.dumps(generated)[1:-1], "<generated>"
                        )
                    for rule in entry["deny_rules"]:
                        if rule.get("id") == generated:
                            rule["id"] = "<generated>"

                # A `created_at` stamped by this run cannot be compared with the one
                # the Rust side stamps a minute later. The seeded values are the
                # interesting ones (a repeated approval keeps its old timestamp), so
                # only a *new* stamp is replaced by a marker, everywhere it appears.
                fresh_stamp = (
                    entry["response"].get("created_at")
                    if response.status_code == 200
                    else None
                )
                seeded = set()
                if seed:
                    try:
                        seeded.update(
                            rule.get("created_at")
                            for rule in json.loads(seed).get("rules", [])
                            if isinstance(rule, dict)
                        )
                    except (ValueError, AttributeError):
                        pass
                if fresh_stamp and fresh_stamp not in seeded:
                    entry["created_at_marked"] = fresh_stamp
                    entry["response"]["created_at"] = "<now>"
                    if entry["file_text"]:
                        entry["file_text"] = entry["file_text"].replace(
                            json.dumps(fresh_stamp)[1:-1], "<now>"
                        )
                    for rule in entry["rules"]:
                        if rule.get("created_at") == fresh_stamp:
                            rule["created_at"] = "<now>"
                entries.append(entry)

        payload = {"cases": entries}
        out = Path(__file__).with_name("policy_write.json")
        out.write_text(json.dumps(payload, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
        print(f"wrote {out} ({len(entries)} cases)")
        return 0


if __name__ == "__main__":
    raise SystemExit(main())
