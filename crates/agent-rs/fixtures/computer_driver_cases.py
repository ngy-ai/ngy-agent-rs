"""Pure driver-helper cases for ``gen_computer.py`` (split under the 700-line rule)."""

from __future__ import annotations

from typing import Any, Dict

from agent.tools import computer_driver
from agent.tools.computer_driver import ComputerDriverError


def driver_cases() -> Dict[str, Any]:
    parse_inputs = [
        "",
        "driver says hello\n",
        '{"ok": true}',
        'starting driver\n{"ok": true}\n',
        "noise\n[1, 2]\n",
        '{"broken": \n{"ok": true}\n',
    ]
    payloads = [
        {"ok": False, "message": "window closed"},
        {"success": False, "error": "no such pid"},
        {"error": {"code": "background_unavailable", "message": "occluded"}},
        {"error": {"detail": "detail message"}},
        {"error": {"code": "", "message": "empty code"}},
        {"ok": False},
        {"ok": True, "pid": 1},
        "plain",
    ]
    payload_errors = []
    for payload in payloads:
        error = computer_driver.error_from_payload(payload)
        payload_errors.append(
            {"payload": payload, "result": error.to_dict() if error is not None else None}
        )
    describe = []
    for error in [
        ComputerDriverError("not_installed", "cua-driver was not found", hint="install it"),
        ComputerDriverError(
            "driver_failed",
            "exited with code 9",
            details={"stderr": "  panic: no daemon  "},
        ),
        ComputerDriverError(
            "driver_failed",
            "exited with code 9",
            details={"stderr": "x" * 600},
        ),
    ]:
        describe.append(
            {
                "code": error.code,
                "message": str(error),
                "hint": error.hint,
                "details": error.details,
                "text": computer_driver.describe_error(error),
            }
        )
    return {
        "parse_stdout": [
            {"input": text, "result": computer_driver._parse_stdout(text)}
            for text in parse_inputs
        ],
        "payload_errors": payload_errors,
        "describe_errors": describe,
    }
