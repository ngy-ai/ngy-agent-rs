"""Capture the confirmation requests, decisions and denials of the real broker.

Run with the source interpreter::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_permission_prompt.py

`PermissionBroker` is the authority for the dialog payload (`summary` / `details`
/ `scopes`), the decision events and the model-facing denial text. Each case
parks the real broker, answers it from a second thread (or lets it time out /
stops it), and records what the broker returned and emitted. Fresh request ids,
timestamps and the temporary workspace path are normalized; `timeout_seconds` is
kept as the value the broker was constructed with so the Rust re-run can match it.
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.file_access import FileAccessConfig  # noqa: E402
from agent.tools.computer_control import build_preview as computer_preview  # noqa: E402
from agent.tools.edit_file import make_edit_preview  # noqa: E402
from agent.tools.permission_rules import PermissionRuleStore  # noqa: E402
from agent.tools.permissions import (  # noqa: E402
    PERMISSION_COMPUTER,
    PERMISSION_EXEC,
    PERMISSION_READ,
    PERMISSION_WRITE,
    PermissionBroker,
    PermissionMode,
    SCOPE_ONCE,
    SCOPE_SESSION,
    SCOPE_ALWAYS,
)


def normalize(value, root: Path):
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if key == "request_id":
                out[key] = "<id>"
            elif key == "created_at":
                out[key] = "<now>"
            else:
                out[key] = normalize(item, root)
        return out
    if isinstance(value, list):
        return [normalize(item, root) for item in value]
    if isinstance(value, str):
        for candidate in (
            root.as_posix(),
            str(root),
            root.as_posix().replace("\\", "/"),
        ):
            if candidate and candidate in value:
                value = value.replace(candidate, "<ws>")
        return value
    return value


def wait_pending(broker: PermissionBroker, timeout: float = 5.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        pending = broker.pending()
        if pending is not None:
            return pending
        time.sleep(0.01)
    raise AssertionError("the broker never asked")


def denial_payload(denial):
    if denial is None:
        return None
    return {"model_text": denial.model_text, "details": denial.details}


def make_broker(root, events, rules, **kwargs):
    def emit(category, title, data):
        events.append(
            {
                "category": category,
                "title": title,
                "data": normalize(data, root),
            }
        )

    return PermissionBroker(
        task_id="task-1",
        emit=emit,
        base_dir=str(root),
        access_config=FileAccessConfig(),
        rules=rules,
        **kwargs,
    )


def run_single(
    label,
    *,
    tool,
    kind,
    arguments,
    action,
    scope=SCOPE_ONCE,
    wait_seconds=0.5,
    mode=PermissionMode.ASK,
    scopes=None,
    preview=None,
):
    tmp = Path(tempfile.mkdtemp())
    root = tmp / "ws"
    root.mkdir()
    (root / ".env").write_text("SECRET=1", encoding="utf-8")
    (root / "a.txt").write_text("old", encoding="utf-8")
    preview_fn = make_edit_preview(base_dir=str(root)) if preview == "edit" else preview
    rules = PermissionRuleStore(tmp / "permission_rules.json")
    events = []
    stop = {"value": False}
    broker = make_broker(
        root,
        events,
        rules,
        mode=mode,
        wait_seconds=wait_seconds,
        should_stop=lambda: stop["value"],
    )
    request = None
    box = {}

    if action in ("auto", "deny_all"):
        box["result"] = broker.check(
            tool, kind, arguments, preview=preview_fn, scopes=scopes
        )
    else:
        def worker():
            box["result"] = broker.check(
                tool, kind, arguments, preview=preview_fn, scopes=scopes
            )

        thread = threading.Thread(target=worker)
        thread.start()
        pending = wait_pending(broker)
        request = normalize(pending.to_payload(), root)
        if action in ("allow", "deny"):
            broker.resolve(pending.request_id, action == "allow", scope)
        elif action == "stop":
            stop["value"] = True
        elif action == "timeout":
            pass
        else:
            raise AssertionError(f"unknown action {action}")
        thread.join(timeout=5.0)
        assert not thread.is_alive(), f"{label}: broker did not finish"

    return {
        "label": label,
        "tool": tool,
        "kind": kind,
        "arguments": arguments,
        "mode": mode.value,
        "action": action,
        "scope": scope if action in ("allow", "deny") else None,
        "wait_seconds": wait_seconds,
        "scopes": list(scopes) if scopes is not None else None,
        "request": request,
        "events": events,
        "result": normalize(denial_payload(box["result"]), root),
        "rules": normalize([rule.to_payload() for rule in rules.list()], root),
    }


def run_sequence(label, *, tool, kind, arguments, first_scope, scopes=None):
    tmp = Path(tempfile.mkdtemp())
    root = tmp / "ws"
    root.mkdir()
    (root / "a.txt").write_text("old", encoding="utf-8")
    rules = PermissionRuleStore(tmp / "permission_rules.json")
    events = []
    broker = make_broker(root, events, rules, mode=PermissionMode.ASK, wait_seconds=0.5)
    first = {}
    request = None

    def worker():
        first["result"] = broker.check(tool, kind, arguments, scopes=scopes)

    thread = threading.Thread(target=worker)
    thread.start()
    pending = wait_pending(broker)
    request = normalize(pending.to_payload(), root)
    broker.resolve(pending.request_id, True, first_scope)
    thread.join(timeout=5.0)
    assert not thread.is_alive(), f"{label}: first check did not finish"
    second_result = broker.check(tool, kind, arguments, scopes=scopes)
    return {
        "label": label,
        "tool": tool,
        "kind": kind,
        "arguments": arguments,
        "mode": PermissionMode.ASK.value,
        "action": "sequence",
        "first_scope": first_scope,
        "wait_seconds": 0.5,
        "scopes": list(scopes) if scopes is not None else None,
        "request": request,
        "events": events,
        "results": [
            normalize(denial_payload(first["result"]), root),
            normalize(denial_payload(second_result), root),
        ],
        "rules": normalize([rule.to_payload() for rule in rules.list()], root),
    }


def main() -> None:
    cases = [
        run_single(
            "exec_allow_once",
            tool="exec_command",
            kind=PERMISSION_EXEC,
            arguments={"command": "echo hi", "description": "Say hi"},
            action="allow",
            scope=SCOPE_ONCE,
        ),
        run_single(
            "code_interpreter_allow_once",
            tool="code_interpreter",
            kind=PERMISSION_EXEC,
            arguments={"code": "result = 2 + 2"},
            action="allow",
            scope=SCOPE_ONCE,
        ),
        run_single(
            "web_browser_allow_once",
            tool="web_browser",
            kind=PERMISSION_READ,
            arguments={"url": "https://example.com/page"},
            action="allow",
            scope=SCOPE_ONCE,
        ),
        run_single(
            "web_browser_unusable_url",
            tool="web_browser",
            kind=PERMISSION_READ,
            arguments={"url": "not a url"},
            action="auto",
        ),
        run_single(
            "web_browser_auto_approve",
            tool="web_browser",
            kind=PERMISSION_READ,
            arguments={"url": "https://example.com/other"},
            action="auto",
            mode=PermissionMode.AUTO_APPROVE,
        ),
        run_single(
            "write_denied",
            tool="write_file",
            kind=PERMISSION_WRITE,
            arguments={"file_path": "a.txt", "content": "hello"},
            action="deny",
        ),
        run_single(
            "edit_denied",
            tool="edit_file",
            kind=PERMISSION_WRITE,
            arguments={"file_path": "a.txt", "old_string": "old", "new_string": "new"},
            action="deny",
            preview="edit",
        ),
        run_single(
            "edit_preview_unavailable",
            tool="edit_file",
            kind=PERMISSION_WRITE,
            arguments={"file_path": "a.txt", "old_string": "absent", "new_string": "new"},
            action="deny",
            preview="edit",
        ),
        run_single(
            "delete_offers_no_always",
            tool="delete_file",
            kind=PERMISSION_WRITE,
            arguments={"file_path": "a.txt"},
            action="deny",
            scopes=(SCOPE_ONCE, SCOPE_SESSION),
        ),
        run_single(
            "read_sensitive_path",
            tool="read_file",
            kind=PERMISSION_READ,
            arguments={"file_path": ".env"},
            action="allow",
        ),
        run_single(
            "timeout_refuses",
            tool="exec_command",
            kind=PERMISSION_EXEC,
            arguments={"command": "ls"},
            action="timeout",
            wait_seconds=0.2,
        ),
        run_single(
            "stop_refuses",
            tool="exec_command",
            kind=PERMISSION_EXEC,
            arguments={"command": "ls"},
            action="stop",
            wait_seconds=5.0,
        ),
        run_single(
            "auto_approve",
            tool="exec_command",
            kind=PERMISSION_EXEC,
            arguments={"command": "ls"},
            action="auto",
            mode=PermissionMode.AUTO_APPROVE,
        ),
        run_single(
            "deny_all",
            tool="exec_command",
            kind=PERMISSION_EXEC,
            arguments={"command": "ls"},
            action="deny_all",
            mode=PermissionMode.DENY_ALL,
        ),
        run_sequence(
            "session_rule_reused",
            tool="exec_command",
            kind=PERMISSION_EXEC,
            arguments={"command": "echo hi"},
            first_scope=SCOPE_SESSION,
        ),
        run_sequence(
            "always_rule_persists_and_reused",
            tool="write_file",
            kind=PERMISSION_WRITE,
            arguments={"file_path": "a.txt", "content": "x"},
            first_scope=SCOPE_ALWAYS,
        ),
        run_single(
            "computer_click_denied",
            tool="computer_control",
            kind=PERMISSION_COMPUTER,
            arguments={
                "action": "click",
                "pid": 10,
                "window_id": "0x2",
                "element_token": "e1",
            },
            action="deny",
            scopes=(SCOPE_ONCE, SCOPE_SESSION),
            preview=computer_preview,
        ),
        run_single(
            "computer_type_text_preview_denied",
            tool="computer_control",
            kind=PERMISSION_COMPUTER,
            arguments={
                "action": "type_text",
                "pid": 7,
                "window_id": "0x2",
                "text": "x" * 500,
                "params": {"button": "left", "long": "y" * 400},
            },
            action="deny",
            scopes=(SCOPE_ONCE, SCOPE_SESSION),
            preview=computer_preview,
        ),
        run_single(
            "computer_launch_app_denied",
            tool="computer_control",
            kind=PERMISSION_COMPUTER,
            arguments={
                "action": "launch_app",
                "aumid": "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            },
            action="deny",
            scopes=(SCOPE_ONCE, SCOPE_SESSION),
            preview=computer_preview,
        ),
        run_single(
            "computer_malformed_action_not_asked",
            tool="computer_control",
            kind=PERMISSION_COMPUTER,
            arguments={"pid": 1},
            action="auto",
            scopes=(SCOPE_ONCE, SCOPE_SESSION),
            preview=computer_preview,
        ),
        run_single(
            "computer_deny_all",
            tool="computer_control",
            kind=PERMISSION_COMPUTER,
            arguments={
                "action": "click",
                "pid": 10,
                "window_id": "0x2",
                "element_token": "e1",
            },
            action="deny_all",
            mode=PermissionMode.DENY_ALL,
            scopes=(SCOPE_ONCE, SCOPE_SESSION),
            preview=computer_preview,
        ),
    ]
    text = json.dumps({"cases": cases}, ensure_ascii=False, indent=1, default=str)
    (HERE / "permission_prompt.json").write_text(text, encoding="utf-8")
    print("wrote permission_prompt.json", len(text), "bytes")


if __name__ == "__main__":
    main()
