"""Capture background-command notifications and write_stdin rules from the real
Python source.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_shell_tools.py

Expected values come from calling the real modules: `agent.tools.write_stdin.rules`,
`agent.tools.write_stdin.render.fit_output`, `agent.tools.write_stdin.render.render`
(with a fake session so the chunk id / wall time are normalised), and
`agent.tools.background.{_label, _tail, BackgroundResult.as_notification}`.
"""

from __future__ import annotations

import json
import re
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace

REPO_ROOT = Path(__file__).resolve().parents[4]
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from agent.tools.background import BackgroundCommand, BackgroundResult, _label, _tail
from agent.tools import pty_session
from agent.tools.exec_command import containment as containment_mod
from agent.tools.exec_command import tty as tty_mod
from agent.tools.write_stdin import render as render_mod
from agent.tools.write_stdin import rules as rules_mod


def error_dict(exc) -> dict:
    return {"message": exc.message, "reason": exc.reason, "details": exc.to_dict()}


def rules_cases() -> dict:
    as_chars = []
    for label, value in [
        ("none", None),
        ("empty", ""),
        ("text", "hello"),
        ("newline", "hello\n"),
        ("ctrl_c", rules_mod.CTRL_C),
        ("number", 7),
        ("list", []),
    ]:
        try:
            as_chars.append({"name": label, "value": value, "expected": {"ok": rules_mod.as_chars(value)}})
        except rules_mod.WriteStdinError as exc:
            as_chars.append({"name": label, "value": value, "expected": {"error": error_dict(exc)}})

    yields = []
    for value in [None, 0, 100, 250, 5000, 40000, 400000, 123.9, True, "fast"]:
        for is_write in (True, False):
            try:
                yields.append(
                    {
                        "value": value,
                        "is_write": is_write,
                        "expected": {"ok": rules_mod.effective_yield_ms(value, is_write)},
                    }
                )
            except rules_mod.WriteStdinError as exc:
                yields.append(
                    {
                        "value": value,
                        "is_write": is_write,
                        "expected": {"error": error_dict(exc)},
                    }
                )

    budgets = []
    for requested in [None, 1, 500, 10000, 0, -5, 100.9, True, "big"]:
        for configured in (0, 100):
            try:
                budgets.append(
                    {
                        "requested": requested,
                        "configured": configured,
                        "expected": {"ok": rules_mod.output_budget(requested, configured)},
                    }
                )
            except rules_mod.WriteStdinError as exc:
                budgets.append(
                    {
                        "requested": requested,
                        "configured": configured,
                        "expected": {"error": error_dict(exc)},
                    }
                )
    return {
        "constants": {
            "default_yield_ms": rules_mod.DEFAULT_YIELD_MS,
            "poll_min_yield_ms": rules_mod.POLL_MIN_YIELD_MS,
            "poll_max_yield_ms": rules_mod.POLL_MAX_YIELD_MS,
            "write_max_yield_ms": rules_mod.WRITE_MAX_YIELD_MS,
            "default_max_output_tokens": rules_mod.DEFAULT_MAX_OUTPUT_TOKENS,
            "ctrl_c": rules_mod.CTRL_C,
        },
        "as_chars": as_chars,
        "yield_ms": yields,
        "output_budget": budgets,
    }


def fit_output_cases() -> list[dict]:
    cases = []
    with tempfile.TemporaryDirectory() as raw:
        directory = Path(raw)
        for name, text, budget in [
            ("small", "hello", 1000),
            ("over_budget", "x" * 5000, 10),
            ("empty", "", 1),
        ]:
            rendered, tokens, truncated, persisted = render_mod.fit_output(
                text, budget, directory
            )
            normalized = rendered.replace(directory.as_posix(), "<dir>")
            if persisted:
                persisted = persisted.replace(directory.as_posix(), "<dir>")
            cases.append(
                {
                    "name": name,
                    "text": text,
                    "budget": budget,
                    "expected": {
                        "rendered": normalized,
                        "tokens": tokens,
                        "truncated": truncated,
                        "persisted": persisted,
                    },
                }
            )
        no_directory_rendered, no_directory_tokens, no_directory_truncated, no_directory_persisted = (
            render_mod.fit_output("y" * 5000, 10, None)
        )
        cases.append(
            {
                "name": "over_budget_without_directory",
                "text": "y" * 5000,
                "budget": 10,
                "expected": {
                    "rendered": no_directory_rendered,
                    "tokens": no_directory_tokens,
                    "truncated": no_directory_truncated,
                    "persisted": no_directory_persisted,
                },
            }
        )
    return cases


def background_cases() -> dict:
    labels = []
    for description, command in [
        ("Build the project", "npm run build"),
        ("", "echo one\necho two"),
        ("   ", "   "),
        ("", "x" * 200),
        ("d" * 130, "cmd"),
    ]:
        labels.append(
            {
                "command": command,
                "description": description,
                "expected": _label(command, description),
            }
        )

    tail_cases = []
    with tempfile.TemporaryDirectory() as raw:
        directory = Path(raw)
        for name, payload in [
            ("short", b"hello\r\n"),
            ("long", b"a" * 700 + b"\r\nlast line\r\n"),
            ("empty", b""),
            ("invalid_utf8", b"ok " + bytes([0xff, 0xfe]) + b"\r\n"),
        ]:
            path = directory / f"{name}.log"
            path.write_bytes(payload)
            tail_cases.append(
                {
                    "name": name,
                    "bytes": list(payload),
                    "expected": _tail(path.as_posix()),
                }
            )
    tail_cases.append({"name": "missing", "bytes": None, "expected": ""})

    records = [
        BackgroundCommand(
            session_id="ab12cd34",
            pid=4242,
            command="echo hi",
            description="Say hello",
            log_path="C:/tmp/out.log",
            tty=False,
        ),
        BackgroundCommand(
            session_id="ffff0000",
            pid=1,
            command="exit 3",
            description="",
            log_path="",
            tty=False,
        ),
    ]
    notifications = [
        {
            "exit_code": 0,
            "tail": "hi",
            "expected": BackgroundResult(records[0], 0, "hi").as_notification(),
        },
        {
            "exit_code": None,
            "tail": "",
            "expected": BackgroundResult(records[1], None, "").as_notification(),
        },
    ]
    return {
        "labels": labels,
        "tails": tail_cases,
        "records": [
            {
                "session_id": r.session_id,
                "pid": r.pid,
                "command": r.command,
                "description": r.description,
                "log_path": r.log_path,
                "tty": r.tty,
            }
            for r in records
        ],
        "notifications": notifications,
    }


def render_case() -> dict:
    session = SimpleNamespace(
        process_id="ab12cd34",
        command=SimpleNamespace(terminal=None),
    )
    model_text, details = render_mod.render(
        session,
        rendered="hello output",
        tokens=12,
        truncated=False,
        persisted=None,
        running=True,
        exit_code=None,
        wall_seconds=0.123456,
        chars_sent="",
        wait_ms=5000,
    )
    model_text = re.sub(r"Chunk ID: [0-9a-f]{6}", "Chunk ID: <chunk>", model_text)
    stopped_text, stopped_details = render_mod.render(
        session,
        rendered="bye",
        tokens=3,
        truncated=False,
        persisted=None,
        running=False,
        exit_code=2,
        wall_seconds=1.0,
        chars_sent=rules_mod.CTRL_C,
        wait_ms=250,
    )
    stopped_text = re.sub(r"Chunk ID: [0-9a-f]{6}", "Chunk ID: <chunk>", stopped_text)
    tty_session = SimpleNamespace(
        process_id="ab12cd34",
        command=SimpleNamespace(terminal=object()),
    )
    tty_text, tty_details = render_mod.render(
        tty_session,
        rendered="hello output",
        tokens=12,
        truncated=False,
        persisted=None,
        running=True,
        exit_code=None,
        wall_seconds=0.123456,
        chars_sent="",
        wait_ms=5000,
    )
    tty_text = re.sub(r"Chunk ID: [0-9a-f]{6}", "Chunk ID: <chunk>", tty_text)
    return {
        "running": {"model_text": model_text, "details": details},
        "exited": {"model_text": stopped_text, "details": stopped_details},
        "running_tty": {"model_text": tty_text, "details": tty_details},
    }


def process_cases() -> dict:
    newlines = []
    for raw in [b"", b"plain", b"hi\n", b"hi\r\n", b"hi\r", b"a\nb\r\n"]:
        newlines.append(
            {
                "input": list(raw),
                "expected": list(pty_session.normalize_windows_input(raw)),
            }
        )
    line_endings = [
        {"input": text, "expected": tty_mod.normalize_line_endings(text)}
        for text in ["a\r\nb\r\n", "a\rb", "plain", ""]
    ]
    containments = []
    for kind, limits, disabled in [
        (
            "windows-job",
            {"active_process_limit": 64, "job_memory_limit_mb": 2048},
            False,
        ),
        ("posix", {}, False),
        ("plain", {}, True),
    ]:
        command = SimpleNamespace(kind=kind, limits=limits)
        containments.append(
            {
                "kind": kind,
                "limits": limits,
                "disabled_by_caller": disabled,
                "expected": containment_mod.containment_report(command, disabled),
            }
        )
    env_names = [
        "DEMO_API_KEY",
        "GITHUB_TOKEN",
        "CLIENT_SECRET",
        "DB_PASSWORD",
        "AWS_CREDENTIAL_FILE",
        "USER_PASSWD",
        "APPDATA",
        "PATH",
        "HOME",
    ]
    secrets = [
        {
            "name": name,
            "expected": bool(containment_mod.SECRET_ENV_PATTERN.search(name)),
        }
        for name in env_names
    ]
    return {
        "newlines": newlines,
        "line_endings": line_endings,
        "containments": containments,
        "secrets": secrets,
        "pass_secret_env_flag": containment_mod.PASS_SECRET_ENV_FLAG,
        "secret_env_pattern": containment_mod.SECRET_ENV_PATTERN.pattern,
        "integrity_unchanged": containment_mod.INTEGRITY_UNCHANGED,
    }


def main() -> None:
    data = {
        "_source": "agent/tools/write_stdin/{rules,render}.py, agent/tools/background.py, agent/tools/{pty_session,process_group}.py, agent/tools/exec_command/{containment,tty}.py",
        "rules": rules_cases(),
        "fit_output": fit_output_cases(),
        "background": background_cases(),
        "render": render_case(),
        "process": process_cases(),
    }
    output = Path(__file__).with_name("shell_tools.json")
    output.write_text(
        json.dumps(data, ensure_ascii=False, indent=1) + "\n", encoding="utf-8", newline="\n"
    )
    print(f"wrote {output.name} {output.stat().st_size} bytes")


if __name__ == "__main__":
    main()
