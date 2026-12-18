"""Capture ``vault_http`` and ``vault_store`` behavior from the real Python source.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_vault.py

Every expected value comes from running the source modules: ``VaultStore``,
``parse_call``, ``variants_of`` / ``scrub_text`` / ``scrub_headers``, the full
``make_vault_http_tool`` with a fake transport, and the permission broker's
request builder. Temporary vault/output paths and generated file names are
replaced by placeholders so the fixture is portable; the Rust replay substitutes
its own temp paths.
"""

from __future__ import annotations

import base64
import json
import os
import re
import sys
import tempfile
from pathlib import Path
from typing import Any, Dict, List, Optional
from urllib.parse import quote

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.permission_rules import PermissionRuleStore  # noqa: E402
from agent.tools.permissions import (  # noqa: E402
    PERMISSION_VAULT,
    PermissionBroker,
    PermissionMode,
    vault_target,
)
from agent.tools.vault_http.arguments import parse_call  # noqa: E402
from agent.tools.vault_http.errors import VaultHttpError  # noqa: E402
from agent.tools.vault_http.request import USER_AGENT, VaultResponse  # noqa: E402
from agent.tools.vault_http.scrub import (  # noqa: E402
    scrub_headers,
    scrub_text,
    variants_of,
)
from agent.tools.vault_http.tool import make_vault_http_tool  # noqa: E402
from agent.tools.vault_store import VaultStore, VaultStoreError  # noqa: E402

SECRET = "ghp_sup3rSecretValue"
KEY = "gh-token"
URL = "https://api.example.com/v1/users"

_STEM = re.compile(r"vault-\d{8}-\d{6}-[0-9a-f]{6}\.txt")


def replace_paths(value: Any, pairs: List[tuple[str, str]]) -> Any:
    if isinstance(value, dict):
        return {key: replace_paths(item, pairs) for key, item in value.items()}
    if isinstance(value, list):
        return [replace_paths(item, pairs) for item in value]
    if isinstance(value, str):
        for old, new in pairs:
            if old:
                value = value.replace(old, new)
        return _STEM.sub("<vault-file>", value)
    return value


def path_pairs(path: Path, label: str) -> List[tuple[str, str]]:
    return [(str(path), label), (path.as_posix(), label)]


# ------------------------------------------------------------------------- store


def store_cases() -> List[Dict[str, Any]]:
    plans = [
        ("wrapped", {"secrets": {KEY: "abc123"}}, [{"op": "get", "key": KEY}]),
        ("bare_mapping", {KEY: "abc123"}, [{"op": "get", "key": KEY}]),
        (
            "sorted_names",
            {"secrets": {"zeta": "v1", "alpha": "v2"}},
            [{"op": "names"}, {"op": "get", "key": "zeta"}],
        ),
        (
            "fresh_read",
            {"secrets": {KEY: "old"}},
            [
                {"op": "get", "key": KEY},
                {"write": {"secrets": {KEY: "new"}}},
                {"op": "get", "key": KEY},
            ],
        ),
        (
            "unknown_key",
            {"secrets": {KEY: "abc123", "billing": "def456"}},
            [{"op": "get", "key": "typo"}],
        ),
        ("empty_vault", {"secrets": {}}, [{"op": "get", "key": KEY}]),
        (
            "non_string_values",
            {"secrets": {KEY: 1234, "other": {"value": "x"}, "ok": "abc"}},
            [{"op": "names"}, {"op": "get", "key": KEY}],
        ),
        (
            "bad_key_name",
            {"secrets": {KEY: "abc123"}},
            [{"op": "get", "key": "   "}, {"op": "get", "key": "x" * 129}],
        ),
        ("missing_file", None, [{"op": "get", "key": KEY}]),
        ("malformed_shape", {"secrets": "x"}, [{"op": "get", "key": KEY}]),
        (
            "null_secrets_falls_back_to_bare",
            {"secrets": None, "alpha": "v2"},
            [{"op": "names"}, {"op": "get", "key": "alpha"}],
        ),
        (
            "keys_are_trimmed",
            {"secrets": {"  spaced  ": "v"}},
            [{"op": "names"}, {"op": "get", "key": "spaced"}],
        ),
    ]
    cases: List[Dict[str, Any]] = []
    for name, initial, steps in plans:
        tmp = Path(tempfile.mkdtemp())
        path = tmp / "vault.json"
        pairs = path_pairs(path, "<vault>")
        if initial is not None:
            path.write_text(json.dumps(initial), encoding="utf-8")
        store = VaultStore(path)
        out_steps: List[Dict[str, Any]] = []
        for step in steps:
            if "write" in step:
                path.write_text(json.dumps(step["write"]), encoding="utf-8")
                out_steps.append({"write": step["write"]})
                continue
            op = step["op"]
            try:
                value = store.names() if op == "names" else store.get(step["key"])
                expected = {"ok": value}
            except VaultStoreError as exc:
                expected = {"error": replace_paths(exc.to_dict(), pairs)}
            out_steps.append(
                {"op": op, "key": step.get("key"), "expected": expected}
            )
        cases.append({"name": name, "initial": initial, "steps": out_steps})
    return cases


# --------------------------------------------------------------------- arguments


def call_view(call: Any) -> Dict[str, Any]:
    return {
        "url": call.target.url,
        "scheme": call.target.scheme,
        "host": call.target.host,
        "authority": call.target.authority,
        "method": call.method,
        "vault_auth_key": call.vault_auth_key,
        "reason": call.reason,
        "auth_scheme": call.auth_scheme,
        "auth_header_name": call.auth_header_name,
        "body": call.body,
        "body_content_type": call.body_content_type,
    }


def argument_cases() -> List[Dict[str, Any]]:
    base = {"url": URL, "vault_auth_key": KEY, "reason": "list users for the ticket"}
    raw_cases = [
        ("minimal", dict(base)),
        (
            "post_body",
            {
                **base,
                "method": "post",
                "body": '{"name": "ada"}',
                "body_content_type": "application/json",
            },
        ),
        ("basic_scheme", {**base, "auth_scheme": "basic"}),
        (
            "custom_scheme",
            {**base, "auth_scheme": "custom", "auth_header_name": "X-Tenant-Key"},
        ),
        ("builtin_with_header", {**base, "auth_header_name": "X-Api-Key"}),
        ("custom_missing_header", {**base, "auth_scheme": "custom"}),
        (
            "framing_header",
            {**base, "auth_scheme": "custom", "auth_header_name": "host"},
        ),
        ("bad_scheme", {**base, "auth_scheme": "token"}),
        ("unknown_argument", {**base, "auth_headers": {"X-Api-Key": "guess"}}),
        ("missing_required", {"url": URL}),
        ("http_url", {**base, "url": "http://api.example.com/v1/users"}),
        ("malformed_url", {**base, "url": "api.example.com/v1/users"}),
        ("file_url", {**base, "url": "file:///etc/passwd"}),
        (
            "credentials_in_url",
            {**base, "url": "https://user:pass@api.example.com/v1"},
        ),
        ("port_kept", {**base, "url": "https://api.example.com:8443/v1"}),
        ("default_port_dropped", {**base, "url": "https://api.example.com:443/v1"}),
        ("bad_method", {**base, "method": "TRACE"}),
        ("get_with_body", {**base, "body": "{}"}),
        ("bad_key", {**base, "vault_auth_key": "bad key"}),
        ("empty_reason", {**base, "reason": "   "}),
        ("long_reason", {**base, "reason": "x" * 501}),
        (
            "long_header_name",
            {**base, "auth_scheme": "custom", "auth_header_name": "X" * 65},
        ),
        ("delete_body", {**base, "method": "DELETE", "body": "bye"}),
        ("method_case_trim", {**base, "method": "  put  "}),
        ("bearer_alias", {**base, "auth_scheme": "Bearer"}),
    ]
    cases: List[Dict[str, Any]] = []
    for name, raw in raw_cases:
        try:
            expected = {"ok": call_view(parse_call(raw))}
        except VaultHttpError as exc:
            expected = {"error": exc.to_dict()}
        cases.append({"name": name, "raw": raw, "expected": expected})
    return cases


# ------------------------------------------------------------------------- scrub


def scrub_cases() -> Dict[str, Any]:
    secrets = [
        SECRET,
        "ada:s3cret",
        "short",
        "a:b",
        'ada:s3"cret\\x',
        "密码:secret",
    ]
    variant_cases = [
        {
            "secret": secret,
            "variants": sorted(variants_of(secret), key=lambda item: (-len(item), item)),
        }
        for secret in secrets
    ]

    basic_secret = "ada:s3cret"
    encoded = base64.b64encode(basic_secret.encode()).decode()
    raw_texts = [
        (
            "all_forms",
            SECRET,
            f"raw={SECRET} b64={base64.b64encode(SECRET.encode()).decode()} "
            f"encoded={quote(SECRET, safe='')} json={json.dumps(SECRET)[1:-1]}",
        ),
        (
            "basic_halves",
            basic_secret,
            f"user ada rejected, password s3cret invalid; full {basic_secret}; "
            f"encoded={quote(basic_secret, safe='')} b64={encoded}",
        ),
        ("no_secret", SECRET, "nothing to hide here"),
    ]
    text_cases = [
        {
            "name": name,
            "secret": secret,
            "input": text,
            "expected": scrub_text(text, variants_of(secret)),
        }
        for name, secret, text in raw_texts
    ]

    echo_headers = {"Content-Type": "application/json", "X-Echo": f"Bearer {SECRET}"}
    many_headers = {f"X-H{index:02d}": f"v{index}" for index in range(61)}
    long_value = "x" * 1005
    header_cases = [
        {
            "name": "echo",
            "headers": echo_headers,
            "secret": SECRET,
            "expected": scrub_headers(echo_headers, variants_of(SECRET)),
        },
        {
            "name": "more_than_sixty",
            "headers": many_headers,
            "secret": SECRET,
            "expected": scrub_headers(many_headers, variants_of(SECRET)),
        },
        {
            "name": "long_value",
            "headers": {"X-Long": long_value},
            "secret": SECRET,
            "expected": scrub_headers({"X-Long": long_value}, variants_of(SECRET)),
        },
    ]
    return {"variants": variant_cases, "text": text_cases, "headers": header_cases}


# ------------------------------------------------------------------ full tool


class FakeTransport:
    def __init__(self, response=None, error=None):
        self.response = response
        self.error = error
        self.calls: List[Dict[str, Any]] = []

    def __call__(self, method, url, headers, body, timeout):
        self.calls.append(
            {
                "method": method,
                "url": url,
                "headers": dict(headers),
                "body": body,
                "timeout": timeout,
            }
        )
        if self.error is not None:
            raise self.error
        return self.response


def response(
    status: int = 200,
    status_text: str = "OK",
    headers: Optional[Dict[str, str]] = None,
    body: bytes = b'[{"name": "ada"}]',
    truncated: bool = False,
    elapsed_ms: int = 12,
) -> VaultResponse:
    return VaultResponse(
        status=status,
        status_text=status_text,
        headers=dict(headers or {"Content-Type": "application/json"}),
        body=body,
        truncated=truncated,
        elapsed_ms=elapsed_ms,
    )


def tool_cases() -> List[Dict[str, Any]]:
    base = {"url": URL, "vault_auth_key": KEY, "reason": "list users for the ticket"}
    cases: List[Dict[str, Any]] = []

    def run_case(
        name: str,
        arguments: Dict[str, Any],
        *,
        reply: Optional[VaultResponse] = None,
        error: Optional[VaultHttpError] = None,
        secrets: Optional[Dict[str, Any]] = None,
        max_tokens: int = 0,
        make_output: bool = False,
        timeout: Optional[float] = None,
        missing_vault: bool = False,
    ) -> None:
        tmp = Path(tempfile.mkdtemp())
        vault_path = tmp / "vault.json"
        vault_secrets = {KEY: SECRET} if secrets is None else secrets
        if not missing_vault:
            vault_path.write_text(
                json.dumps({"secrets": vault_secrets}), encoding="utf-8"
            )
        output = tmp / "output" if make_output else None
        fake = FakeTransport(response=reply, error=error)
        tool = make_vault_http_tool(
            vault=VaultStore(vault_path),
            transport=fake,
            max_tokens=max_tokens,
            output_directory=output,
            timeout=timeout,
        )
        result = tool(**arguments)
        persisted_text = None
        if isinstance(result, dict) and result.get("persisted_path"):
            persisted_text = Path(result["persisted_path"]).read_text(encoding="utf-8")
        pairs = path_pairs(vault_path, "<vault>")
        if output is not None:
            pairs += path_pairs(output, "<output>")
        sent = []
        for call in fake.calls:
            headers = {
                key: ("<ua>" if value == USER_AGENT else value)
                for key, value in call["headers"].items()
            }
            entry = {
                "method": call["method"],
                "url": call["url"],
                "headers": headers,
                "body": (
                    call["body"].decode("utf-8", "replace")
                    if call["body"] is not None
                    else None
                ),
            }
            if timeout is not None:
                entry["timeout"] = call["timeout"]
            sent.append(entry)
        case: Dict[str, Any] = {
            "name": name,
            "arguments": arguments,
            "vault_secrets": None if missing_vault else vault_secrets,
            "max_tokens": max_tokens,
            "output_dir": make_output,
            "timeout": timeout,
            "outcome": replace_paths(result, pairs),
            "sent": sent,
        }
        if persisted_text is not None:
            case["persisted_text"] = persisted_text
        if reply is not None:
            case["response"] = {
                "status": reply.status,
                "status_text": reply.status_text,
                "headers": [[key, value] for key, value in reply.headers.items()],
                "body_b64": base64.b64encode(reply.body).decode("ascii"),
                "truncated": reply.truncated,
                "elapsed_ms": reply.elapsed_ms,
            }
        if error is not None:
            case["error"] = {
                "message": error.message,
                "reason": error.reason,
                "details": error.details,
            }
        cases.append(case)

    run_case("bearer_get", dict(base), reply=response())
    run_case(
        "basic_auth",
        {**base, "auth_scheme": "basic"},
        secrets={KEY: "ada:s3cret"},
        reply=response(),
    )
    run_case(
        "custom_header",
        {**base, "auth_scheme": "custom", "auth_header_name": "X-Tenant-Key"},
        reply=response(),
    )
    run_case(
        "x_api_key",
        {**base, "auth_scheme": "header_x_api_key"},
        reply=response(),
    )
    run_case(
        "post_body",
        {
            **base,
            "method": "POST",
            "body": '{"name": "ada"}',
            "body_content_type": "application/json",
        },
        reply=response(201, "Created", body=b'{"ok": true}'),
    )
    run_case(
        "timeout_forwarded",
        dict(base),
        reply=response(),
        timeout=7.0,
    )
    run_case(
        "auth_header_collides_with_default",
        {**base, "auth_scheme": "custom", "auth_header_name": "Accept"},
        reply=response(),
    )
    run_case(
        "unicode_body_sent_utf8",
        {**base, "method": "POST", "body": '{"name": "阿达"}'},
        reply=response(),
    )
    echo_secret = "ada:s3cret"
    encoded = base64.b64encode(echo_secret.encode()).decode()
    echo_body = (
        f"raw={echo_secret} b64={encoded} encoded={quote(echo_secret, safe='')} "
        f"user=ada password=s3cret"
    ).encode()
    run_case(
        "scrub_echo",
        {**base, "auth_scheme": "basic"},
        secrets={KEY: echo_secret},
        reply=response(
            401,
            "Unauthorized",
            {
                "Content-Type": "text/plain",
                "X-Echo": f"Bearer {echo_secret}",
            },
            echo_body,
            False,
            5,
        ),
    )
    run_case(
        "redirect_absolute",
        dict(base),
        reply=response(
            302,
            "Found",
            {"Location": f"https://evil.example.net/steal?t={SECRET}"},
            b"",
            False,
            3,
        ),
    )
    run_case(
        "redirect_relative",
        dict(base),
        reply=response(
            302, "Found", {"Location": "/login"}, b"", False, 2
        ),
    )
    run_case(
        "redirect_without_location",
        dict(base),
        reply=response(
            302, "Found", {"Content-Type": "text/plain"}, b"", False, 2
        ),
    )
    run_case(
        "truncated_response",
        dict(base),
        reply=response(
            200,
            "OK",
            {"Content-Type": "text/plain"},
            b"abcdef",
            True,
            1,
        ),
    )
    big_text = "row " * 1200
    run_case(
        "large_body_without_directory",
        dict(base),
        reply=response(
            200,
            "OK",
            {"Content-Type": "text/plain"},
            big_text.encode(),
            False,
            7,
        ),
        max_tokens=1,
    )
    run_case(
        "large_body_persisted",
        dict(base),
        reply=response(
            200,
            "OK",
            {"Content-Type": "text/plain"},
            big_text.encode(),
            False,
            7,
        ),
        max_tokens=1,
        make_output=True,
    )
    run_case(
        "transport_error_scrubbed",
        dict(base),
        error=VaultHttpError(
            f"Could not connect while sending Authorization: Bearer {SECRET}",
            reason="connection_failed",
            url=URL,
            echo=f"Bearer {SECRET}",
        ),
    )
    run_case(
        "unknown_key",
        {**base, "vault_auth_key": "billing-api"},
        reply=response(),
    )
    run_case("missing_vault", dict(base), missing_vault=True)
    run_case(
        "http_url",
        {**base, "url": "http://api.example.com/v1/users"},
        reply=response(),
    )
    run_case(
        "charset_latin1",
        dict(base),
        reply=response(
            200,
            "OK",
            {"Content-Type": "text/plain; charset=ISO-8859-1"},
            b"caf\xe9",
            False,
            1,
        ),
    )
    run_case(
        "charset_cp1252",
        dict(base),
        reply=response(
            200,
            "OK",
            {"Content-Type": "text/plain; charset=windows-1252"},
            b"caf\xe9\x80",
            False,
            1,
        ),
    )
    run_case(
        "charset_unknown_falls_back",
        dict(base),
        reply=response(
            200,
            "OK",
            {"Content-Type": "text/plain; charset=weird-charset"},
            b"hi",
            False,
            1,
        ),
    )
    return cases


# -------------------------------------------------------------------- permission


def permission_cases() -> Dict[str, Any]:
    tmp = Path(tempfile.mkdtemp())
    broker = PermissionBroker(
        task_id="task-1",
        emit=None,
        mode=PermissionMode.ASK,
        wait_seconds=0.05,
        rules=PermissionRuleStore(path=tmp / "rules.json"),
    )
    base = {"url": URL, "vault_auth_key": KEY, "reason": "list users for the ticket"}
    arguments = [
        dict(base),
        {**base, "url": "https://api.example.com:8443/v1/users"},
        {**base, "url": "https://api.example.com:443/x"},
        {
            **base,
            "method": "post",
            "auth_scheme": "Custom",
            "auth_header_name": "X-Tenant-Key",
            "body": '{"name": "ada"}',
            "body_content_type": "application/vnd.api+json",
            "reason": "p" * 220,
        },
        {**base, "url": "http://api.example.com/v1"},
        {"reason": "no key"},
        {**base, "vault_auth_key": "  spaced-key  "},
    ]
    cases = []
    for raw in arguments:
        target = vault_target(raw)
        if target is not None:
            request = broker._build_request("vault_http", PERMISSION_VAULT, target, raw)
            expected = {
                "summary": request.summary,
                "details": request.details,
                "scopes": list(request.scopes),
                "kind": request.kind,
            }
        else:
            expected = None
        cases.append({"arguments": raw, "target": target, "expected": expected})
    return {
        "cases": cases,
        "long_reason_limit": 200,
    }


def main() -> None:
    data = {
        "_source": "agent/tools/vault_http/*.py, agent/tools/vault_store.py",
        "store": store_cases(),
        "arguments": argument_cases(),
        "scrub": scrub_cases(),
        "tool": tool_cases(),
        "permission": permission_cases(),
    }
    output = HERE / "vault.json"
    output.write_text(
        json.dumps(data, ensure_ascii=False, indent=1) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"wrote {output.name} {output.stat().st_size} bytes")


if __name__ == "__main__":
    main()
