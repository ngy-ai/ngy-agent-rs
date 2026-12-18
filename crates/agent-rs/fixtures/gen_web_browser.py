"""Capture ``web_browser`` validation, bounds, error mapping and payload shapes.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_web_browser.py

Every expected value comes from the real Python modules: ``_action_of``,
``make_web_browser_tool`` (validation failures happen before any browser is
launched), ``_text_fields`` / ``clamp``, ``media_type_of`` / ``is_textual``,
``translate_error``, the environment readers ``timeout_seconds`` / ``viewport`` /
``channel``, ``save_png``, and the payload shapers ``_failure_from`` /
``_redirect_payload``. The live Playwright navigation path is covered by Rust
tests against a local HTTP server (ADR-245).
"""

from __future__ import annotations

import importlib
import json
import os
import re
import shutil
import sys
import tempfile
from pathlib import Path
from typing import Any, Dict, List, Optional

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.registry import ToolRegistry  # noqa: E402
from agent.tools.web_browser import make_web_browser_tool  # noqa: E402
from agent.tools.web_browser.chromium import _unavailable, translate_error  # noqa: E402
from agent.tools.web_browser.errors import WebBrowserError  # noqa: E402
from agent.tools.web_browser.limits import channel, timeout_millis, timeout_seconds, viewport  # noqa: E402
from agent.tools.web_browser.media import is_textual, media_type_of  # noqa: E402
from agent.tools.web_browser.screenshot import save_png  # noqa: E402

tool_mod = importlib.import_module("agent.tools.web_browser.tool")
rendered_mod = importlib.import_module("agent.tools.web_browser.rendered")

STEM_RE = re.compile(r"browse-[A-Za-z0-9-]+(\.(?:txt|png))")


def normalize_root(value: Any, root: Path) -> Any:
    if isinstance(value, dict):
        return {key: normalize_root(item, root) for key, item in value.items()}
    if isinstance(value, list):
        return [normalize_root(item, root) for item in value]
    if isinstance(value, str):
        for candidate in (str(root), root.as_posix()):
            if candidate:
                value = value.replace(candidate, "<out>")
        return STEM_RE.sub(r"browse-<stem>\1", value)
    return value


def action_cases() -> List[Dict[str, Any]]:
    cases = []
    for raw in [None, "", "   ", "navigate", "screenshot", " SCREENSHOT ", "NAVIGATE", "download", 5, True, ["navigate"]]:
        entry: Dict[str, Any] = {"raw": raw}
        try:
            entry["action"] = tool_mod._action_of(raw)
        except WebBrowserError as exc:
            entry["error"] = exc.to_dict()
        cases.append(entry)
    return cases


def invalid_calls() -> List[Dict[str, Any]]:
    tool = make_web_browser_tool(max_tokens=25000, output_directory=None, timeout=1)
    arguments_list = [
        {"url": ""},
        {"url": "   "},
        {"url": "example.com"},
        {"url": "http://"},
        {"url": "ftp://example.com/x"},
        {"url": "file:///etc/passwd"},
        {"url": "http://user:pw@example.com/"},
        {"url": "http://example.com/a\nb"},
        {"url": None},
        {"url": 123},
        {"url": "http://example.com", "action": "download"},
        {"url": "", "action": 5},
        {"url": "", "action": ""},
        {"url": "", "action": None},
        {"url": "http://example.com/path", "action": True},
        {"url": "https://example.com/路径?q=1", "action": "Invalid"},
        {"url": " http:// "},
        {"url": "http://example.com:99999/"},
        {"url": "http://example.com/a\tb"},
        {"url": "http://[bad"},
    ]
    cases = []
    for index, arguments in enumerate(arguments_list):
        outcome = tool(**arguments)
        cases.append(
            {
                "name": f"case_{index}",
                "arguments": arguments,
                "model_text": outcome.model_text,
                "details": outcome.details,
            }
        )
    return cases


def registry_error(name: str, arguments: Dict[str, Any]) -> Dict[str, Any]:
    registry = ToolRegistry(enabled_tools=["web_browser"])
    try:
        registry.execute_tool("web_browser", arguments)
    except Exception as exc:  # noqa: BLE001 - the failure is the fixture
        return {"name": name, "arguments": arguments, "error": str(exc)}
    raise AssertionError(f"{name} did not raise")


def argument_errors() -> List[Dict[str, Any]]:
    return [
        registry_error("missing_url", {}),
        registry_error("action_only", {"action": "screenshot"}),
        registry_error("unexpected_with_url", {"url": "http://127.0.0.1/page.html", "extra": 1}),
        registry_error("unexpected_only", {"extra": 1}),
        registry_error(
            "first_unexpected_wins",
            {"zzz": 1, "url": "http://127.0.0.1/", "aaa": 2},
        ),
    ]


def clamp_cases() -> List[Dict[str, Any]]:
    cases = []
    for text in ["", "hello", "a" * 50000, "a" * 50001, "é" * 50001, "😀" * 50001]:
        clamped, capped = tool_mod.clamp(text)
        cases.append(
            {
                "length": len(text),
                "text": text,
                "clamped": clamped,
                "capped": capped,
            }
        )
    return cases


def media_cases() -> List[Dict[str, Any]]:
    headers = [
        "",
        "text/html; charset=utf-8",
        "TEXT/PLAIN",
        " application/json ; charset=utf-8",
        "application/vnd.api+json",
        "application/atom+xml",
        "application/pdf",
        "text/event-stream",
        "application/x-yaml",
        "application/octet-stream",
        "image/png",
        "application/xhtml+xml",
    ]
    return [
        {
            "header": header,
            "media_type": media_type_of(header),
            "textual": is_textual(media_type_of(header)),
        }
        for header in headers
    ]


def translate_cases() -> List[Dict[str, Any]]:
    cases: List[Dict[str, Any]] = []
    timeout_type = type("TimeoutError", (Exception,), {})
    for timeout in [15.0, 20.0, 1.5, 120.0]:
        exc = timeout_type("Timeout")
        cases.append(
            {
                "name": f"timeout_{timeout:g}",
                "kind": "timeout",
                "message": "",
                "timeout": timeout,
                "expected": translate_error(exc, timeout=timeout).to_dict(),
            }
        )
    messages = [
        "net::ERR_TOO_MANY_REDIRECTS at http://example.com/",
        "net::ERR_NAME_NOT_RESOLVED at http://example.invalid/",
        "net::ERR_NAME_RESOLUTION_FAILED",
        "net::ERR_CERT_AUTHORITY_INVALID at https://x/",
        "net::ERR_SSL_VERSION_OR_CIPHER_MISMATCH",
        "SSL protocol error at https://x/",
        "ssl_error handshake failed",
        "net::ERR_INVALID_URL",
        "net::ERR_UNSUPPORTED_SCHEME",
        "net::ERR_CONNECTION_REFUSED at http://127.0.0.1:9/",
        "net::ERR_CONNECTION_CLOSED",
        "net::ERR_CONNECTION_RESET",
        "net::ERR_CONNECTION_ABORTED",
        "net::ERR_CONNECTION_TIMED_OUT",
        "net::ERR_TIMED_OUT",
        "net::ERR_ADDRESS_UNREACHABLE",
        "net::ERR_INTERNET_DISCONNECTED",
        "net::ERR_EMPTY_RESPONSE",
        "Target page, context or browser has been closed",
        "Target closed",
        "Browser closed",
        "page.goto: something unexpected",
        "Download is starting",
    ]
    for index, message in enumerate(messages):
        expected = translate_error(RuntimeError(message), timeout=15).to_dict()
        cases.append(
            {
                "name": f"error_{index}",
                "kind": "error",
                "message": message,
                "timeout": 15,
                "expected": expected,
            }
        )
    return cases


def with_env(name: str, value: Optional[str], callback):
    old = os.environ.get(name)
    if value is None:
        os.environ.pop(name, None)
    else:
        os.environ[name] = value
    try:
        return callback()
    finally:
        if old is None:
            os.environ.pop(name, None)
        else:
            os.environ[name] = old


def limit_cases() -> Dict[str, Any]:
    timeouts = []
    for raw in [None, "", "   ", "abc", "0", "-2", "1.5", "500", "120", " 20 "]:
        expected = with_env("WEB_BROWSER_TIMEOUT_SECONDS", raw, timeout_seconds)
        timeouts.append({"raw": raw, "expected": expected})
    viewports = []
    for raw in [
        None,
        "",
        "bad",
        "500x400",
        " 800X600 ",
        "0x300",
        "-5x10",
        "600x",
        "600x400x200",
        " 600 x 400 ",
        "6_00x400",
        "+600x+400",
    ]:
        expected = with_env("WEB_BROWSER_VIEWPORT", raw, viewport)
        viewports.append({"raw": raw, "expected": list(expected)})
    channels = []
    for raw in [None, "", "   ", " msedge ", "chrome"]:
        expected = with_env("WEB_BROWSER_CHANNEL", raw, channel)
        channels.append({"raw": raw, "expected": expected})
    millis = [
        {"seconds": seconds, "millis": timeout_millis(seconds)}
        for seconds in [20, 1.5, 0.001, 120, 0.0001]
    ]
    return {
        "timeouts": timeouts,
        "viewports": viewports,
        "channels": channels,
        "millis": millis,
    }


def text_field_cases() -> List[Dict[str, Any]]:
    tmp = Path(tempfile.mkdtemp(prefix="ngy-webbrowser-fixture-"))
    cases = []

    def case(name: str, text: str, max_tokens: int, directory: Optional[Path]) -> None:
        fields = tool_mod._text_fields(
            text,
            max_tokens=max_tokens,
            provider="",
            model="",
            directory=directory,
        )
        normalized = normalize_root(fields, tmp)
        entry = {
            "name": name,
            "text": text,
            "max_tokens": max_tokens,
            "directory": "out" if directory is not None else None,
            "fields": normalized,
        }
        path = fields.get("persisted_path")
        if path:
            entry["saved_content"] = Path(path).read_text(encoding="utf-8")
        cases.append(entry)

    case("empty", "", 25000, tmp)
    case("whitespace", " \n\t ", 25000, tmp)
    case("short", "hello world", 25000, tmp)
    case("capped_not_persisted", "0123456789" * 5000 + "extra", 250000, tmp)
    case("persisted", "a" * 300, 50, tmp)
    case("persisted_nul", "abc\x00def" * 100, 100, tmp)
    case("no_directory", "a" * 300, 50, None)
    shutil.rmtree(tmp, ignore_errors=True)
    return cases


def screenshot_cases() -> List[Dict[str, Any]]:
    tmp = Path(tempfile.mkdtemp(prefix="ngy-webbrowser-shot-"))
    png = b"\x89PNG\r\n\x1a\nfake screenshot bytes"
    cases = []
    path, error = save_png(None, tmp)
    cases.append({"name": "none", "png_present": False, "directory": "out", "path": path, "error": error})
    path, error = save_png(b"", tmp)
    cases.append({"name": "empty", "png_present": False, "directory": "out", "path": path, "error": error})
    path, error = save_png(png, None)
    cases.append({"name": "no_directory", "png_present": True, "directory": None, "path": path, "error": error})
    path, error = save_png(png, tmp)
    saved = None
    if path:
        saved = Path(path).read_bytes().decode("latin-1")
    cases.append(
        {
            "name": "saved",
            "png_present": True,
            "directory": "out",
            "path": normalize_root(path, tmp) if path else None,
            "error": error,
            "saved_text": saved,
        }
    )
    shutil.rmtree(tmp, ignore_errors=True)
    return cases


def failure_cases() -> List[Dict[str, Any]]:
    cases = []

    def add_error_case(name: str, error: WebBrowserError, url_fallback: str) -> None:
        payload = tool_mod._failure_from(error, url=url_fallback)
        cases.append(
            {
                "name": name,
                "kind": "error",
                "error": error.to_dict(),
                "url_fallback": url_fallback,
                "payload": payload,
                "model_text": json.dumps(payload),
            }
        )

    add_error_case(
        "http_error",
        WebBrowserError(
            "The server answered 404 Not Found.",
            "http_error",
            url="http://127.0.0.1:9/missing",
            code=404,
            code_text="Not Found",
            content_type="text/plain; charset=utf-8",
        ),
        "http://raw/",
    )
    add_error_case(
        "not_text_media",
        rendered_mod._not_text("application/octet-stream", 11, "http://127.0.0.1:9/a.bin"),
        "http://raw/",
    )
    add_error_case(
        "not_text_no_media",
        rendered_mod._not_text(None, 0, "http://127.0.0.1:9/a.bin"),
        "http://raw/",
    )
    timeout_error = translate_error(type("TimeoutError", (Exception,), {})("Timeout"), timeout=15.0)
    timeout_error.details.setdefault("url", "http://127.0.0.1:9/slow")
    add_error_case("timeout", timeout_error, "http://raw/")
    connection_error = translate_error(
        RuntimeError("net::ERR_CONNECTION_REFUSED at http://127.0.0.1:9/"), timeout=15
    )
    connection_error.details.setdefault("url", "http://127.0.0.1:9/")
    add_error_case("connection_failed", connection_error, "http://raw/")
    unavailable = with_env("WEB_BROWSER_CHANNEL", None, lambda: _unavailable("no browser"))
    add_error_case("browser_unavailable", unavailable, "http://raw/")

    def add_redirect_case(name: str, rendered: Any) -> None:
        payload = tool_mod._redirect_payload(rendered)
        cases.append(
            {
                "name": name,
                "kind": "redirect",
                "rendered": {
                    "url": rendered.url,
                    "status": rendered.status,
                    "redirect_to": rendered.redirect_to,
                },
                "payload": payload,
                "model_text": json.dumps(payload),
            }
        )

    add_redirect_case(
        "redirect_302",
        rendered_mod.RenderedPage(
            requested_url="http://127.0.0.1:9/redirect-other",
            url="http://127.0.0.1:9/redirect-other",
            status=302,
            title="",
            text="",
            content_type="",
            redirect_to="http://example.invalid/page.html",
        ),
    )
    add_redirect_case(
        "redirect_no_status",
        rendered_mod.RenderedPage(
            requested_url="http://127.0.0.1:9/x",
            url="http://127.0.0.1:9/x",
            status=0,
            title="",
            text="",
            content_type="",
            redirect_to="http://other.example/",
        ),
    )
    return cases


def main() -> None:
    data = {
        "_source": "agent/tools/web_browser/*.py",
        "empty_page_text": tool_mod.EMPTY_PAGE_TEXT,
        "actions": action_cases(),
        "invalid_calls": invalid_calls(),
        "argument_errors": argument_errors(),
        "clamp": clamp_cases(),
        "media": media_cases(),
        "translate": translate_cases(),
        "limits": limit_cases(),
        "text_fields": text_field_cases(),
        "screenshots": screenshot_cases(),
        "failures": failure_cases(),
    }
    output = HERE / "web_browser.json"
    output.write_text(
        json.dumps(data, ensure_ascii=False, indent=1) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"wrote {output.name} {output.stat().st_size} bytes")


if __name__ == "__main__":
    main()
