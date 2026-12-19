"""Capture MCP client behavior from the real Python source.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/mcp-probe/fixtures/gen_mcp.py

The session cases drive the real `agent.mcp.session` helpers with a recording
fake session; the tool metadata cases call the bridge's own private description
and parameter helpers; permission cases call the real `PermissionBroker` with a
throwaway rule store. The tool-call cases spawn a throwaway stdio server written
to a temporary file (no network), exactly like the source's `mcp_tool_call_test`.
"""

from __future__ import annotations

import base64
import json
import os
import shlex
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.mcp import bridge as mcp_bridge  # noqa: E402
from agent.mcp import session as mcp_session  # noqa: E402
from agent.mcp.jsonrpc import (  # noqa: E402
    decode_message,
    describe_error,
    encode_message,
    error_message,
    notification_message,
    request_message,
)
from agent.mcp.models import McpToolInfo  # noqa: E402
from agent.mcp.names import remote_of, server_of, tool_name  # noqa: E402
from agent.mcp.prompt import append_server_status  # noqa: E402
from agent.mcp.sse import parse_events  # noqa: E402
from agent.mcp.tool_call import call_server_tool  # noqa: E402
from agent.mcp.transport import (  # noqa: E402
    normalize_transport,
    open_session,
    resolve_headers,
)
from agent.tools import file_access  # noqa: E402
from agent.tools.permission_rules import PermissionRuleStore  # noqa: E402
from agent.tools.permissions import (  # noqa: E402
    PERMISSION_MCP,
    PermissionBroker,
    PermissionMode,
)
from agent.tools.registry import ToolRegistry  # noqa: E402

PNG_BYTES = b"\x89PNG\r\n\x1a\n"
PNG_B64 = base64.b64encode(PNG_BYTES).decode("ascii")

CALL_SERVER = r'''
import json
import sys


def send(payload):
    sys.stdout.write(json.dumps(payload) + "\n")
    sys.stdout.flush()


for raw in sys.stdin:
    raw = raw.strip()
    if not raw:
        continue
    message = json.loads(raw)
    method = message.get("method")
    request_id = message.get("id")
    if method == "initialize":
        send({
            "jsonrpc": "2.0",
            "id": request_id,
            "result": {
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "fake-call", "version": "1.0.0"},
            },
        })
        continue
    if method == "tools/call":
        params = message.get("params") or {}
        if params.get("name") == "fail":
            send({
                "jsonrpc": "2.0",
                "id": request_id,
                "result": {
                    "isError": True,
                    "content": [{"type": "text", "text": "it broke"}],
                },
            })
        else:
            arguments = json.dumps(params.get("arguments") or {}, sort_keys=True)
            send({
                "jsonrpc": "2.0",
                "id": request_id,
                "result": {"content": [{"type": "text", "text": "echo " + arguments}]},
            })
        continue
    if request_id is not None:
        send({"jsonrpc": "2.0", "id": request_id, "result": {}})
'''


class RecordingSession:
    def __init__(self, results):
        self.results = list(results)
        self.requests = []
        self.notifications = []
        self.closed = False

    def request(self, method, params, timeout):
        self.requests.append({"method": method, "params": params, "timeout": timeout})
        value = self.results.pop(0)
        if isinstance(value, Exception):
            raise value
        return value

    def notify(self, method, params=None):
        self.notifications.append({"method": method, "params": params})

    def close(self):
        self.closed = True


def transport_cases():
    spellings = [
        "stdio",
        " SSE ",
        "http",
        "HTTP",
        "streamable",
        "streamable-http",
        "streamable_http",
        "websocket",
        "",
    ]
    return [{"input": value, "expected": normalize_transport(value)} for value in spellings]


def header_cases():
    raws = [
        {"Authorization": "Bearer token", "X-Empty": "", "": "ignored"},
        [{"name": "X-A", "value": " 1 "}, {"name": "X-B", "value": "2"}],
        [["X-A", "1"], ["X-B", "2"]],
        [{"name": "X-A", "value": "1"}, {"name": "X-A", "value": "2"}],
        [],
        None,
        False,
        {"X-Empty": "   "},
        "Bearer token",
        [{"name": "Bad Name", "value": "1"}],
        [{"name": "OnlyName"}],
        [{"name": "X", "value": "1", "extra": "ignored"}],
        "not-a-list",
    ]
    out = []
    for raw in raws:
        try:
            expected = resolve_headers(raw)
        except Exception as exc:  # noqa: BLE001 - the refusal is the evidence
            expected = {"error": str(exc)}
        out.append({"raw": raw, "expected": expected})
    return out


def _replace_vault_path(value, root: Path):
    if isinstance(value, dict):
        return {key: _replace_vault_path(item, root) for key, item in value.items()}
    if isinstance(value, list):
        return [_replace_vault_path(item, root) for item in value]
    if isinstance(value, str):
        vault = root / "vault.json"
        for old in (str(vault), vault.as_posix()):
            value = value.replace(old, "<vault>")
        return value
    return value


def vault_header_cases():
    """`vault:<key>` header references resolved through the real VaultStore."""
    cases = [
        (
            "resolved",
            {"secrets": {"mcp-token": "Bearer test-token"}},
            [{"name": "Authorization", "value": "vault:mcp-token"}],
        ),
        (
            "trimmed_key",
            {"secrets": {"mcp-token": "Bearer test-token"}},
            {"X-Token": "vault:  mcp-token  "},
        ),
        (
            "literal_and_vault",
            {"secrets": {"mcp-token": "Bearer test-token"}},
            {"X-Tenant": "acme", "Authorization": "vault:mcp-token"},
        ),
        (
            "missing_key",
            {"secrets": {"mcp-token": "Bearer test-token"}},
            [{"name": "Authorization", "value": "vault:nope"}],
        ),
        (
            "empty_key",
            {"secrets": {"mcp-token": "Bearer test-token"}},
            [{"name": "X", "value": "vault:"}],
        ),
        ("empty_vault", {"secrets": {}}, {"X": "vault:mcp-token"}),
        ("missing_file", None, {"X": "vault:mcp-token"}),
        (
            "long_key",
            {"secrets": {"mcp-token": "Bearer test-token"}},
            {"X": "vault:" + "k" * 129},
        ),
    ]
    out = []
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        vault = root / "vault.json"
        previous = os.environ.get("VAULT_SECRETS_PATH")
        try:
            for label, contents, raw in cases:
                if vault.exists():
                    vault.unlink()
                if contents is not None:
                    vault.write_text(json.dumps(contents), encoding="utf-8")
                os.environ["VAULT_SECRETS_PATH"] = str(vault)
                try:
                    expected = resolve_headers(raw)
                except Exception as exc:  # noqa: BLE001 - the refusal is the evidence
                    expected = {"error": str(exc)}
                out.append(
                    {
                        "label": label,
                        "vault": contents,
                        "raw": raw,
                        "expected": _replace_vault_path(expected, root),
                    }
                )
        finally:
            if previous is None:
                os.environ.pop("VAULT_SECRETS_PATH", None)
            else:
                os.environ["VAULT_SECRETS_PATH"] = previous
    return out


def open_session_cases():
    presets = [
        {"transport": "websocket", "target": "ws://example.com"},
        {"transport": "stdio", "target": "   "},
        {"transport": "stdio", "target": "x", "headers": {"A": "b"}},
        {"transport": "stdio", "target": "x", "headers": "oops"},
        {"transport": "http", "target": ""},
        {"transport": "sse", "target": "   "},
    ]
    out = []
    for preset in presets:
        try:
            session = open_session(preset)
            session.close()
            expected = {"ok": True, "type": type(session).__name__}
        except Exception as exc:  # noqa: BLE001
            expected = {"error": str(exc)}
        out.append({"preset": preset, "expected": expected})
    return out


def tool_call_cases():
    """One hand-run call against a throwaway stdio server, from `tool_call.py`."""
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        script = root / "fake_call_server.py"
        script.write_text(CALL_SERVER, encoding="utf-8")
        parts = [sys.executable, str(script)]
        if os.name == "nt":
            target = " ".join(f'"{part}"' for part in parts)
        else:
            target = shlex.join(parts)
        normalized = {"transport": "stdio", "target": "<fixture-server>"}
        live = {"transport": "stdio", "target": target}
        cases = [
            ("success", normalized, live, "echo-json", {"text": "hi"}),
            ("no_arguments", normalized, live, "echo-json", None),
            ("is_error", normalized, live, "fail", {}),
            ("empty_tool_name", normalized, live, "   ", {}),
            (
                "unknown_transport",
                {"transport": "websocket", "target": "ws://x"},
                {"transport": "websocket", "target": "ws://x"},
                "echo-json",
                {},
            ),
            (
                "empty_target",
                {"transport": "stdio", "target": "  "},
                {"transport": "stdio", "target": "  "},
                "echo-json",
                {},
            ),
            (
                "headers_on_stdio",
                {"transport": "stdio", "target": "<fixture-server>", "headers": {"A": "b"}},
                {"transport": "stdio", "target": target, "headers": {"A": "b"}},
                "echo-json",
                {},
            ),
        ]
        out = []
        for label, preset, live_preset, tool, arguments in cases:
            result = call_server_tool(live_preset, tool, arguments)
            expected = result.as_dict()
            # Wall-clock timing is not part of the contract.
            expected.pop("duration_ms", None)
            out.append(
                {
                    "label": label,
                    "preset": preset,
                    "tool": tool,
                    "arguments": arguments,
                    "expected": expected,
                }
            )
        return out


def name_cases():
    cases = [
        ("filesystem", "read_file", []),
        ("@org/filesystem server!", "read file (recursive)", []),
        ("filesystem", "x" * 200, []),
        ("filesystem", "x" * 200, ["mcp__filesystem__" + "x" * 44]),
        ("filesystem", "read_file", ["mcp__filesystem__read_file"]),
        ("filesystem", "read_file", ["mcp__filesystem__read_file", "mcp__filesystem__read_file_2"]),
        ("a" * 100, "tool", []),
        ("", "", []),
    ]
    out = []
    for server, tool, taken in cases:
        out.append(
            {
                "server": server,
                "tool": tool,
                "taken": taken,
                "expected": tool_name(server, tool, taken),
            }
        )
    return out


def name_parse_cases():
    names = [
        "mcp__filesystem__read_file",
        "mcp__filesystem",
        "mcp__",
        "mcp__s__",
        "read_file",
        "",
        "mcp__a__b__c",
    ]
    return [
        {"name": name, "server": server_of(name), "remote": remote_of(name)}
        for name in names
    ]


def prompt_cases():
    cases = [
        ("base prompt", []),
        (
            "base",
            [{"name": "filesystem", "ok": True, "tool_count": 2, "error": ""}],
        ),
        (
            "base",
            [{"name": "filesystem", "ok": False, "tool_count": 0, "error": "npm 404"}],
        ),
        (
            "base",
            [{"name": "fs", "ok": True, "tool_count": 1}],
        ),
        (
            "base",
            [
                {
                    "name": "fs",
                    "ok": False,
                    "error": "first line\nstderr:\nsecond",
                }
            ],
        ),
    ]
    return [
        {
            "prompt": prompt,
            "statuses": statuses,
            "expected": append_server_status(prompt, statuses),
        }
        for prompt, statuses in cases
    ]


def sse_cases():
    groups = [
        ["event: message", 'data: {"id": 1}', ""],
        ["data: first", "data: second", ""],
        ["data: payload", ""],
        [": keep-alive", "", "data: payload", ""],
        ["event: endpoint\r\n", "data: /messages\r\n", "\r\n"],
        ["data: last"],
        ["data:ok", "nonsense", ""],
        ["id: 42", "retry: 1000", "data: payload", ""],
        ["event: endpoint", "data: ", ""],
    ]
    out = []
    for lines in groups:
        events = parse_events(lines)
        out.append(
            {
                "lines": lines,
                "expected": [{"event": event.event, "data": event.data} for event in events],
            }
        )
    return out


def jsonrpc_cases():
    decode_lines = [
        ' { "jsonrpc": "2.0", "id": 1, "result": {} } ',
        "",
        "not json",
        '["array"]',
        '{"jsonrpc": "1.0", "id": 1}',
        "{bad " + "x" * 260,
    ]
    decoded = []
    for line in decode_lines:
        try:
            decoded.append({"line": line, "expected": decode_message(line)})
        except Exception as exc:  # noqa: BLE001
            decoded.append({"line": line, "expected": {"error": str(exc)}})
    errors = [
        {"code": -32601, "message": "no such method"},
        {"message": "  plain  "},
        {"code": 0, "message": ""},
        {"code": "E", "message": "bad"},
        "not a mapping",
        {"code": None, "message": "Only code missing"},
    ]
    return {
        "messages": [
            {"kind": "request", "expected": request_message(7, "tools/list")},
            {
                "kind": "request_params",
                "expected": request_message(8, "tools/call", {"name": "x", "arguments": {}}),
            },
            {"kind": "notification", "expected": notification_message("notifications/initialized")},
            {"kind": "error", "expected": error_message("abc", -32601, "not supported")},
            {
                "kind": "encoded",
                "input": {
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "x",
                    "params": {"q": "中文", "items": [1, 2]},
                },
                "expected": encode_message(
                    {
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "x",
                        "params": {"q": "中文", "items": [1, 2]},
                    }
                ),
            },
        ],
        "describe": [
            {"input": error, "expected": describe_error(error)} for error in errors
        ],
        "decode": decoded,
    }


def session_cases():
    cases = []

    init_results = [
        {
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "fake", "version": "1.0"},
        }
    ]
    recorder = RecordingSession(init_results)
    info = mcp_session.initialize(recorder, 60.0)
    cases.append(
        {
            "label": "initialize",
            "operation": "initialize",
            "results": init_results,
            "expected": {
                "info": {
                    "name": info.name,
                    "version": info.version,
                    "protocol_version": info.protocol_version,
                },
                "requests": recorder.requests,
                "notifications": recorder.notifications,
            },
        }
    )

    missing_results = [{"protocolVersion": "2024-11-05"}]
    recorder = RecordingSession(missing_results)
    info = mcp_session.initialize(recorder, 10.0)
    cases.append(
        {
            "label": "initialize_missing_server_info",
            "operation": "initialize",
            "results": missing_results,
            "expected": {
                "info": {
                    "name": info.name,
                    "version": info.version,
                    "protocol_version": info.protocol_version,
                },
                "requests": recorder.requests,
                "notifications": recorder.notifications,
            },
        }
    )

    pages = [
        {
            "tools": [
                {
                    "name": " a ",
                    "description": 123,
                    "inputSchema": {"type": "object", "properties": {}},
                },
                {"name": "   "},
                {"name": 5},
                {"name": "b", "description": None, "inputSchema": "not-a-dict"},
            ],
            "nextCursor": "c2",
        },
        {"tools": [{"name": "c"}], "nextCursor": ""},
    ]
    recorder = RecordingSession(pages)
    tools = mcp_session.list_tools(recorder, 5.0)
    cases.append(
        {
            "label": "list_pages",
            "operation": "list_tools",
            "results": pages,
            "expected": {
                "tools": [tool.as_dict() for tool in tools],
                "requests": recorder.requests,
            },
        }
    )

    tight = [
        {"tools": [{"name": f"t{i}"}], "nextCursor": "again"} for i in range(20)
    ]
    recorder = RecordingSession(tight)
    tools = mcp_session.list_tools(recorder, 5.0)
    cases.append(
        {
            "label": "list_stops_after_twenty_pages",
            "operation": "list_tools",
            "results": tight,
            "expected": {
                "count": len(tools),
                "request_count": len(recorder.requests),
                "last_params": recorder.requests[-1]["params"],
            },
        }
    )

    call_results = [
        (
            "call_text",
            [
                {
                    "content": [
                        {"type": "text", "text": "hello"},
                        {"type": "text", "text": "world"},
                    ]
                }
            ],
        ),
        (
            "call_structured",
            [{"content": [], "structuredContent": {"a": 1, "b": ["x", 2], "中": "文"}}],
        ),
        (
            "call_blocks",
            [
                {
                    "content": [
                        {
                            "type": "resource",
                            "resource": {"uri": "file://x", "text": "body"},
                        },
                        {"type": "resource", "resource": "raw-resource"},
                        {"type": "image", "data": PNG_B64, "mimeType": "image/png"},
                        {
                            "type": "image",
                            "data": "!!!!",
                            "mimeType": "image/png",
                        },
                        {"type": "audio", "mimeType": "audio/wav"},
                        {"type": "custom", "x": 1},
                    ]
                }
            ],
        ),
        ("call_empty", [{"content": []}]),
        (
            "call_is_error",
            [
                {
                    "content": [{"type": "text", "text": "it broke"}],
                    "isError": True,
                }
            ],
        ),
    ]
    for label, results in call_results:
        recorder = RecordingSession(results)
        try:
            outcome = mcp_session.call_tool(recorder, "echo", {"text": "hi"}, 120.0)
            expected = {
                "ok": True,
                "text": outcome.model_text,
                "images": [
                    {
                        "name": Path(image.path).name,
                        "mime_type": image.mime_type,
                        "hex": Path(image.path).read_bytes().hex(),
                    }
                    for image in outcome.images
                ],
            }
        except Exception as exc:  # noqa: BLE001
            expected = {
                "ok": False,
                "error": str(exc),
                "error_type": type(exc).__name__,
            }
        expected["requests"] = recorder.requests
        cases.append(
            {
                "label": label,
                "operation": "call_tool",
                "results": results,
                "expected": expected,
            }
        )
    return cases


def tool_metadata_cases():
    cases = [
        (
            "filesystem",
            "fake-tools",
            "echo",
            "Echo the text back",
            {"type": "object", "properties": {"text": {"type": "string"}}},
        ),
        (
            "filesystem",
            "filesystem",
            "no-schema",
            "",
            {},
        ),
        (
            "alias",
            "real-name",
            "odd",
            "  spaced  ",
            {"properties": [], "title": "custom"},
        ),
    ]
    out = []
    for label, server_name, name, description, schema in cases:
        tool = McpToolInfo(name=name, description=description, input_schema=schema)
        server = mcp_bridge._ConnectedServer(label, server_name, None, (tool,))
        out.append(
            {
                "label": label,
                "server_name": server_name,
                "tool": {
                    "name": name,
                    "description": description,
                    "input_schema": schema,
                },
                "expected": {
                    "description": mcp_bridge._description(server, tool),
                    "parameters": mcp_bridge._parameters(tool),
                },
            }
        )
    return out


def schema_cases():
    registry = ToolRegistry(enabled_tools=[])
    registry.register_tool(
        name="mcp__filesystem__echo",
        function=lambda **arguments: None,
        description="Echo the text back\n\nProvided by MCP server filesystem.",
        parameters={"type": "object", "properties": {"text": {"type": "string"}}},
        permission=PERMISSION_MCP,
        category="other",
    )
    return {
        protocol: registry.get_tool_schemas(protocol)
        for protocol in (
            "openai",
            "anthropic",
            "anthropic_compatible",
            "gemini",
            "bedrock",
            "mcp",
        )
    }


def permission_cases():
    with tempfile.TemporaryDirectory() as temporary:
        rules = PermissionRuleStore(path=Path(temporary) / "rules.json")
        broker = PermissionBroker(
            task_id="task-1",
            mode=PermissionMode.ASK,
            rules=rules,
            access_config=file_access.FileAccessConfig(),
        )
        cases = [
            ("mcp__filesystem__echo", {"text": "hello"}),
            ("mcp__filesystem__read_file", {"file_path": "a.txt", "中": "文"}),
            ("mcp__filesystem__read_file", {"x": "y" * 9000}),
            ("mcp__odd", {"x": 1}),
            ("not_mcp", {}),
        ]
        out = []
        for tool, arguments in cases:
            target = broker._target(tool, PERMISSION_MCP, arguments)
            request = broker._build_request(tool, PERMISSION_MCP, target, arguments)
            out.append(
                {
                    "tool": tool,
                    "arguments": arguments,
                    "expected": {
                        "target": target,
                        "summary": request.summary,
                        "details": request.details,
                        "scopes": list(request.scopes),
                    },
                }
            )
        return out


def main() -> None:
    payload = {
        "_source": "agent/mcp/*.py, agent/tools/permissions.py, agent/tools/registry.py",
        "transports": transport_cases(),
        "headers": header_cases(),
        "vault_headers": vault_header_cases(),
        "open_session": open_session_cases(),
        "tool_call": tool_call_cases(),
        "names": name_cases(),
        "name_parse": name_parse_cases(),
        "prompts": prompt_cases(),
        "sse": sse_cases(),
        "jsonrpc": jsonrpc_cases(),
        "sessions": session_cases(),
        "tool_metadata": tool_metadata_cases(),
        "schemas": schema_cases(),
        "permissions": permission_cases(),
    }
    text = json.dumps(payload, ensure_ascii=False, indent=1)
    (HERE / "mcp.json").write_text(text, encoding="utf-8")
    print("wrote mcp.json", len(text), "bytes")


if __name__ == "__main__":
    main()
