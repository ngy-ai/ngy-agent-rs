"""Capture ``computer_observe`` / ``computer_control`` behavior from Python.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_computer.py

The driver process itself is mocked (as the source tests do): what matters
here is the request the tools build, the session label, the state rendering
and output budget, the error mapping, and the confirmation preview. Every
expected value comes from calling the real ``make_observe_tool`` /
``make_control_tool`` / ``computer_state`` / ``computer_driver`` functions.
Temporary output paths, timestamped stems and screenshot files are normalized.
"""

from __future__ import annotations

import copy
import json
import os
import re
import sys
import tempfile
from pathlib import Path
from typing import Any, Dict, List, Optional
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
sys.path.insert(0, str(HERE))
os.chdir(PYROOT)

from agent.tools import computer_driver, computer_state  # noqa: E402
from agent.tools.computer_control import (  # noqa: E402
    CONTROL_ACTIONS,
    build_preview,
    make_control_tool,
)
from agent.tools.computer_driver import ComputerDriverError  # noqa: E402
from agent.tools.computer_observe import make_observe_tool  # noqa: E402
from agent.tools.computer_observe.tool import _OBSERVE_ACTIONS  # noqa: E402
from computer_driver_cases import driver_cases  # noqa: E402

_STEM_RE = re.compile(
    r"(computer-(?:shot|desktop|state)-)\d{8}-\d{6}-[0-9a-f]{6}"
)


def normalize(value: Any, root: Optional[Path]) -> Any:
    if isinstance(value, dict):
        return {key: normalize(item, root) for key, item in value.items()}
    if isinstance(value, list):
        return [normalize(item, root) for item in value]
    if isinstance(value, str):
        if root is not None:
            raw = str(root)
            for candidate in (raw, raw.replace("\\", "/"), root.as_posix()):
                if candidate:
                    value = value.replace(candidate, "<out>")
        return _STEM_RE.sub(r"\1<stem>", value)
    return value


def outcome_payload(outcome: Any) -> Dict[str, Any]:
    category = outcome.event_category
    return {
        "model_text": outcome.model_text,
        "event_category": category.value if category is not None else None,
        "event_title": outcome.event_title,
        "details": copy.deepcopy(outcome.details),
        "images": [
            {
                "path": image.path,
                "mime_type": image.mime_type,
                "detail": image.detail,
            }
            for image in outcome.images
        ],
    }


def observe_case(
    name: str,
    arguments: Dict[str, Any],
    *,
    response: Any,
    error: Optional[Exception] = None,
    max_tokens: int = 0,
    write_shot: bool = False,
) -> Dict[str, Any]:
    with tempfile.TemporaryDirectory() as tmp:
        output = Path(tmp)
        tool = make_observe_tool(
            task_id="task-1", max_tokens=max_tokens, output_directory=output
        )
        calls: List[Dict[str, Any]] = []

        def fake_call(tool_name: str, payload: Dict[str, Any], **kwargs: Any) -> Any:
            calls.append(
                {
                    "tool": tool_name,
                    "payload": copy.deepcopy(payload),
                    "session": kwargs.get("session", ""),
                    "timeout": kwargs.get(
                        "timeout", computer_driver.DEFAULT_TIMEOUT_SECONDS
                    ),
                }
            )
            if write_shot and payload.get("screenshot_out_file"):
                shot = Path(payload["screenshot_out_file"])
                shot.parent.mkdir(parents=True, exist_ok=True)
                shot.write_bytes(b"\x89PNG\r\n\x1a\nfake")
            if error is not None:
                raise error
            return copy.deepcopy(response)

        with patch("agent.tools.computer_driver.call_tool", side_effect=fake_call):
            outcome = tool(**arguments)
        return {
            "name": name,
            "arguments": arguments,
            "max_tokens": max_tokens,
            "write_screenshot": write_shot,
            "response": normalize(copy.deepcopy(response), output),
            "error": (
                {
                    "code": error.code,
                    "message": str(error),
                    "hint": error.hint,
                    "details": error.details,
                }
                if error is not None
                else None
            ),
            "calls": normalize(calls, output),
            "result": normalize(outcome_payload(outcome), output),
        }


def control_case(
    name: str,
    arguments: Dict[str, Any],
    *,
    response: Any = None,
    error: Optional[Exception] = None,
) -> Dict[str, Any]:
    tool = make_control_tool(task_id="task-1")
    calls: List[Dict[str, Any]] = []

    def fake_call(tool_name: str, payload: Dict[str, Any], **kwargs: Any) -> Any:
        calls.append(
            {
                "tool": tool_name,
                "payload": copy.deepcopy(payload),
                "session": kwargs.get("session", ""),
                "timeout": kwargs.get(
                    "timeout", computer_driver.DEFAULT_TIMEOUT_SECONDS
                ),
            }
        )
        if error is not None:
            raise error
        return copy.deepcopy(response if response is not None else {"ok": True})

    with patch("agent.tools.computer_driver.call_tool", side_effect=fake_call):
        outcome = tool(**arguments)
    return {
        "name": name,
        "arguments": arguments,
        "response": copy.deepcopy(response if response is not None else {"ok": True}),
        "error": (
            {
                "code": error.code,
                "message": str(error),
                "hint": error.hint,
                "details": error.details,
            }
            if error is not None
            else None
        ),
        "calls": calls,
        "result": normalize(outcome_payload(outcome), None),
    }


_WINDOW_STATE = {
    "ok": True,
    "app": {"name": "Notepad"},
    "tree": [
        {
            "role": "Window",
            "title": "Untitled - Notepad",
            "children": [
                {
                    "role": "Button",
                    "name": "Save",
                    "element_token": "e1",
                    "bounds": {"x": 10, "y": 20, "width": 60, "height": 30},
                },
                {
                    "role": "Edit",
                    "name": "Text editor",
                    "value": "hello",
                    "element_token": "e2",
                },
            ],
        }
    ],
}


def observe_cases() -> List[Dict[str, Any]]:
    return [
        observe_case(
            "get_window_state",
            {"action": "get_window_state", "pid": 123, "window_id": "0x2"},
            response=_WINDOW_STATE,
        ),
        observe_case(
            "get_window_state_with_written_screenshot",
            {"action": "get_window_state", "pid": 1, "window_id": 2},
            response=_WINDOW_STATE,
            write_shot=True,
        ),
        observe_case(
            "screenshot_false",
            {
                "action": "get_window_state",
                "pid": 1,
                "window_id": 2,
                "screenshot": False,
            },
            response=_WINDOW_STATE,
        ),
        observe_case(
            "screenshot_string_false",
            {
                "action": "get_desktop_state",
                "screenshot": " no ",
            },
            response={"ok": True},
        ),
        observe_case(
            "screenshot_bad_boolean",
            {"action": "get_desktop_state", "screenshot": "maybe"},
            response={"ok": True},
        ),
        observe_case(
            "list_windows_missing_pid",
            {"action": "list_windows"},
            response={},
        ),
        observe_case(
            "list_windows_hex_pid",
            {"action": "list_windows", "pid": "0x10"},
            response={"ok": True, "windows": [{"pid": 16, "window_id": 2}]},
        ),
        observe_case(
            "list_windows_bool_pid",
            {"action": "list_windows", "pid": True},
            response={},
        ),
        observe_case(
            "list_apps",
            {"action": "list_apps"},
            response={
                "ok": True,
                "apps": [
                    {"pid": 111, "name": "notepad", "title": "Untitled - Notepad"},
                    {"pid": 222, "name": "calc", "title": "Calculator"},
                ],
            },
        ),
        observe_case(
            "get_desktop_state",
            {"action": "get_desktop_state"},
            response={"ok": True},
        ),
        observe_case(
            "get_browser_state",
            {"action": "get_browser_state", "pid": 5, "window_id": "0x2"},
            response={"ok": True, "tree": [{"role": "Document", "name": "Example"}]},
        ),
        observe_case(
            "window_id_non_numeric",
            {"action": "get_browser_state", "pid": 5, "window_id": "win-abc"},
            response={"ok": True},
        ),
        observe_case(
            "unknown_action",
            {"action": "rm_rf"},
            response={},
        ),
        observe_case(
            "missing_action",
            {},
            response={},
        ),
        observe_case(
            "driver_error_with_hint",
            {"action": "list_apps"},
            response={},
            error=ComputerDriverError("not_installed", "cua-driver was not found", hint="install it"),
        ),
        observe_case(
            "driver_error_with_stderr",
            {"action": "list_apps"},
            response={},
            error=ComputerDriverError(
                "driver_failed",
                "exited with code 9",
                details={"stderr": "panic: no daemon"},
            ),
        ),
        observe_case(
            "failure_payload",
            {"action": "list_apps"},
            response={"ok": False, "error": {"code": "window_not_found", "message": "gone"}},
        ),
        observe_case(
            "oversized_tree",
            {"action": "get_window_state", "pid": 1, "window_id": "0x2"},
            response={
                "tree": [
                    {
                        "role": "Button",
                        "name": f"button-{index}",
                        "element_token": f"e{index}",
                    }
                    for index in range(600)
                ]
            },
            max_tokens=50,
        ),
    ]


def control_cases() -> List[Dict[str, Any]]:
    return [
        control_case(
            "click_with_token",
            {"action": "click", "pid": 10, "window_id": "0x2", "element_token": "e1"},
            response={"ok": True, "route": "accessibility"},
        ),
        control_case(
            "click_without_target",
            {"action": "click", "pid": 10, "window_id": "0x2"},
        ),
        control_case(
            "click_with_point",
            {"action": "click", "pid": 10, "window_id": "0x2", "x": 5, "y": 6},
        ),
        control_case(
            "click_missing_pid",
            {"action": "click", "element_token": "e1"},
        ),
        control_case(
            "launch_app_without_target",
            {"action": "launch_app"},
        ),
        control_case(
            "launch_app_by_aumid",
            {
                "action": "launch_app",
                "aumid": "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            },
            response={"ok": True, "pid": 42},
        ),
        control_case(
            "type_text_requires_text",
            {"action": "type_text", "pid": 1, "window_id": 2},
        ),
        control_case(
            "hotkey_plus_string",
            {"action": "hotkey", "pid": 1, "keys": "Ctrl + S"},
        ),
        control_case(
            "hotkey_requires_keys",
            {"action": "hotkey", "pid": 1},
        ),
        control_case(
            "drag_requires_all_points",
            {"action": "drag", "pid": 1, "from_x": 1, "from_y": 2, "to_x": 3},
        ),
        control_case(
            "scroll_requires_delta_or_direction",
            {"action": "scroll", "pid": 1},
        ),
        control_case(
            "set_window_frame_requires_size",
            {"action": "set_window_frame", "pid": 1, "width": 100},
        ),
        control_case(
            "bring_to_front_requires_window",
            {"action": "bring_to_front", "pid": 1},
        ),
        control_case(
            "delivery_mode_rejected",
            {
                "action": "click",
                "pid": 1,
                "window_id": 2,
                "element_token": "e1",
                "delivery_mode": "auto",
            },
        ),
        control_case(
            "background_unavailable",
            {"action": "click", "pid": 1, "window_id": 2, "element_token": "e1"},
            response={
                "ok": False,
                "error": {"code": "background_unavailable", "message": "target is occluded"},
            },
        ),
        control_case(
            "stale_element_token",
            {"action": "click", "pid": 1, "window_id": 2, "element_token": "e0"},
            response={
                "ok": False,
                "error": {"code": "stale_element_token", "message": "token expired"},
            },
        ),
        control_case(
            "unverifiable_effect",
            {"action": "type_text", "pid": 1, "window_id": 2, "text": "hi"},
            response={"ok": True, "effect": "unverifiable"},
        ),
        control_case(
            "synthetic_events_and_unchanged",
            {"action": "type_text", "pid": 1, "window_id": 2, "text": "hi"},
            response={"ok": True, "route": "synthetic_events", "changed": False},
        ),
        control_case(
            "params_escape_hatch_named_wins",
            {
                "action": "click",
                "pid": 1,
                "window_id": 2,
                "element_token": "e1",
                "params": {"button": "left", "pid": 999, "session": "hijack"},
            },
        ),
        control_case(
            "urls_string_and_blank_fields",
            {
                "action": "launch_app",
                "urls": "https://example.com/",
                "name": "   ",
                "path": None,
                "session": "ignored",
            },
        ),
        control_case(
            "unknown_action",
            {"action": "explode"},
        ),
        control_case(
            "missing_action",
            {},
        ),
        control_case(
            "driver_error_with_stderr",
            {"action": "click", "pid": 1, "window_id": 2, "element_token": "e1"},
            error=ComputerDriverError(
                "driver_failed",
                "exited with code 9",
                details={"stderr": "panic: no daemon", "exit_code": 9},
            ),
        ),
    ]


def preview_cases() -> List[Dict[str, Any]]:
    cases = [
        {
            "action": "type_text",
            "pid": 7,
            "window_id": "0x2",
            "text": "x" * 500,
        },
        {"action": "launch_app", "path": "C:/Windows/notepad.exe"},
        {
            "action": "click",
            "pid": 1,
            "window_id": "0x2",
            "element_token": "e1",
            "params": {"button": "left", "long": "y" * 400},
        },
        {"action": "  ", "pid": 1},
        {"pid": 1, "x": 2},
        {"action": "scroll", "pid": 1, "delta_y": 5, "amount": 0},
    ]
    return [
        {"arguments": arguments, "result": build_preview(copy.deepcopy(arguments))}
        for arguments in cases
    ]


def state_cases() -> Dict[str, Any]:
    window_state = _WINDOW_STATE
    deep = {"role": "Root", "children": []}
    cursor = deep
    for level in range(14):
        child: Dict[str, Any] = {"role": f"Level{level}"}
        cursor["children"] = [child]
        cursor = child
    many = [
        {"role": "Button", "name": f"b{index}", "element_token": f"e{index}"}
        for index in range(450)
    ]
    alt_node = {
        "control_type": "Pane",
        "automationId": "main",
        "elementToken": "tok-1",
        "frame": [1, 2, 300.5, 200],
        "value": "  spaced\nvalue  ",
        "enabled": False,
        "focused": True,
        "selected": True,
        "nodes": [{"role": "Text", "title": "hello", "bounds": {"left": 1, "top": 2, "w": 3, "h": 4}}],
    }
    compact_payloads = [
        ("window_tree", window_state),
        ("deep_tree", {"tree": deep}),
        ("node_limit", {"tree": many}),
        ("list_payload", [{"role": "Button", "name": "ok"}]),
        ("empty_payload", {}),
        ("alt_keys", alt_node),
        ("not_a_node_dict", {"ok": True, "apps": []}),
    ]
    compact = []
    for name, payload in compact_payloads:
        text, stats = computer_state.compact_window_state(copy.deepcopy(payload))
        compact.append(
            {
                "name": name,
                "payload": payload,
                "text": normalize(text, None),
                "stats": stats,
            }
        )

    listings = []
    for name, payload, max_tokens in [
        (
            "apps",
            {
                "ok": True,
                "apps": [
                    {"pid": 111, "name": "notepad", "title": "Untitled - Notepad"},
                    {
                        "pid": 222,
                        "name": "calc",
                        "title": "Calculator",
                        "visible": True,
                        "focused": False,
                        "app": "",
                    },
                ],
            },
            0,
        ),
        ("no_items", {"ok": True, "message": "nothing"}, 0),
        (
            "many_items",
            {"items": [{"pid": index, "name": f"app-{index}"} for index in range(205)]},
            100000,
        ),
        ("over_budget", {"apps": [{"pid": 1, "name": "x" * 100}]}, 5),
    ]:
        text, details = computer_state.render_listing(
            copy.deepcopy(payload), header="Header", max_tokens=max_tokens
        )
        listings.append(
            {
                "name": name,
                "payload": payload,
                "header": "Header",
                "max_tokens": max_tokens,
                "text": normalize(text, None),
                "details": details,
            }
        )

    rendered = []
    for name, payload, header, max_tokens in [
        ("window_state", window_state, "Window state (pid=1, window_id=2).", 0),
        ("over_budget", window_state, "Window state.", 10),
        ("truncated_nodes", {"tree": many}, "Window state.", 100000),
        ("no_header", {"ok": True}, "", 0),
    ]:
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            text, details = computer_state.render_state(
                copy.deepcopy(payload),
                header=header,
                max_tokens=max_tokens,
                output_directory=output,
            )
            files = sorted(
                path.relative_to(output).as_posix()
                for path in output.rglob("*")
                if path.is_file()
            )
            rendered.append(
                {
                    "name": name,
                    "payload": payload,
                    "header": header,
                    "max_tokens": max_tokens,
                    "text": normalize(text, output),
                    "details": normalize(details, output),
                    "files": normalize(files, output),
                }
            )
    return {"compact": compact, "listings": listings, "rendered": rendered}


def main() -> None:
    data = {
        "_source": "agent/tools/computer_driver.py, computer_state.py, "
        "computer_observe/tool.py, computer_control/{tool,preview}.py",
        "limits": {
            "max_state_nodes": computer_state.MAX_STATE_NODES,
            "max_depth": computer_state.MAX_DEPTH,
            "max_name_chars": computer_state.MAX_NAME_CHARS,
            "max_value_chars": computer_state.MAX_VALUE_CHARS,
            "max_item_chars": computer_state.MAX_ITEM_CHARS,
            "default_timeout_seconds": computer_driver.DEFAULT_TIMEOUT_SECONDS,
            "default_session": computer_driver.DEFAULT_SESSION,
            "driver_binary_env": computer_driver.DRIVER_BINARY_ENV,
            "driver_binary_name": computer_driver.DRIVER_BINARY_NAME,
            "result_preview_chars": 1500,
            "text_preview_chars": 200,
            "params_preview_chars": 300,
        },
        "observe_actions": list(_OBSERVE_ACTIONS),
        "control_actions": list(CONTROL_ACTIONS),
        "observe_cases": observe_cases(),
        "control_cases": control_cases(),
        "preview_cases": preview_cases(),
        "state": state_cases(),
        "driver": driver_cases(),
    }
    text = json.dumps(data, ensure_ascii=False, indent=1)
    (HERE / "computer.json").write_text(text, encoding="utf-8")
    print("wrote computer.json", len(text), "bytes")


if __name__ == "__main__":
    main()
