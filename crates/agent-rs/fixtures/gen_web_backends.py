"""Capture live mock-server receipts for `web_search` and `web_fetch`.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_web_backends.py

Both real tool factories run against a throwaway localhost server that plays every
backend. No request leaves the machine; provider payloads, headers, receipts,
errors and persisted files are frozen exactly as the source produced them.
"""

from __future__ import annotations

import base64
import json
import os
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.web_fetch import limits as fetch_limits  # noqa: E402
from agent.tools.web_fetch import make_web_fetch_tool  # noqa: E402
from agent.tools.web_search import limits as search_limits  # noqa: E402
from agent.tools.web_search import make_web_search_tool  # noqa: E402

for name in (
    "WEB_SEARCH_PROVIDER",
    "WEB_SEARCH_API_KEY",
    "WEB_SEARCH_BASE_URL",
    "WEB_SEARCH_DEFAULT_NUM_RESULTS",
    "WEB_SEARCH_TIMEOUT_SECONDS",
    "WEB_FETCH_PROVIDER",
    "WEB_FETCH_API_KEY",
    "WEB_FETCH_BASE_URL",
    "WEB_FETCH_TIMEOUT_SECONDS",
    "TOOL_OUTPUT_MAX_TOKENS",
):
    os.environ.pop(name, None)

DDG_HTML = """<!DOCTYPE html>
<html><body>
<div class="result results_links">
  <h2 class="result__title">
    <a rel="nofollow" class="result__a"
       href="//duckduckgo.com/l/?uddg=https%3A%2F%2Freact.dev%2Fblog%2Freact-19&amp;rut=abc">React
      <b>19</b> release</a>
  </h2>
  <a class="result__snippet" href="#">The latest <b>React</b> is 19.2.</a>
</div>
<div class="result results_links">
  <h2 class="result__title"><a class="result__a" href="https://docs.example.com/guide">Docs</a></h2>
  <a class="result__snippet" href="#">Guide text</a>
</div>
<h2><a class="result__a" href="javascript:void(0)">Sponsored</a></h2>
</body></html>
"""
EMPTY_HTML = '<html><body><div class="no-results">No results.</div></body></html>'
CHALLENGE_HTML = (
    '<html><body><div class="anomaly-modal">'
    "Unfortunately, bots use DuckDuckGo too.</div></body></html>"
)
MANY_HTML = "<html><body>" + "".join(
    f'<div class="result"><h2 class="result__title">'
    f'<a class="result__a" href="https://example.com/item/{index}">Item {index}</a>'
    f'</h2><a class="result__snippet" href="#">Snippet number {index} with enough '
    f"words to fill some space in the rendered list.</a></div>"
    for index in range(25)
) + "</body></html>"
TAVILY_JSON = {
    "results": [
        {"title": "Tavily One", "url": "https://tavily.example/one", "content": "First"},
        {"title": "Second", "url": "https://second.example/two", "content": "Second"},
    ]
}
SERPER_JSON = {
    "organic": [{"title": "Serper One", "link": "https://serper.example/one", "snippet": "Serper"}]
}
BING_JSON = {
    "webPages": {"value": [{"name": "Bing One", "url": "https://bing.example/one", "snippet": "Bing"}]}
}
DEEPSEEK_JSON = {
    "results": [
        {
            "title": "DeepSeek One",
            "url": "https://deepseek.example/one",
            "snippet": "Short snippet",
            "summary": "Long summary written for the model",
        },
        {
            "title": "DeepSeek Two",
            "url": "https://deepseek.example/two",
            "snippet": "Only a snippet here",
            "summary": "",
        },
    ]
}
PAGE_HTML = b"""<!DOCTYPE html>
<html>
<head>
  <title>Example Domain</title>
  <style>body { color: red; }</style>
  <script>alert('not content')</script>
</head>
<body>
  <h1>Example Domain</h1>
  <p>This domain is for <b>examples</b> and <a href="/docs">docs</a>.</p>
  <ul>
    <li>first</li>
    <li>second
      <ul><li>nested</li></ul>
    </li>
  </ul>
  <pre>def add(a, b):
    return a + b</pre>
  <table>
    <tr><th>Name</th><th>Value</th></tr>
    <tr><td>a</td><td>1</td></tr>
  </table>
  <div hidden>secret-token</div>
</body>
</html>
"""
LATIN_HTML = "<html><head><title>Kaffee</title></head><body><p>café</p></body></html>"
LARGE_TEXT = ("0123456789" * 20 + "\n") * 300
BINARY_BODY = b"\x00\x01\x02BINARY"


class _ServerHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    calls: list = []

    def do_GET(self):  # noqa: N802
        parts = urlsplit(self.path)
        self._record("GET", parts, b"")
        path = parts.path
        if path == "/ddg/":
            return self._send(200, "text/html; charset=utf-8", DDG_HTML.encode())
        if path == "/ddg/empty":
            return self._send(200, "text/html; charset=utf-8", EMPTY_HTML.encode())
        if path == "/ddg/many":
            return self._send(200, "text/html; charset=utf-8", MANY_HTML.encode())
        if path == "/ddg/challenge":
            return self._send(200, "text/html; charset=utf-8", CHALLENGE_HTML.encode())
        if path == "/ddg/broken":
            return self._send(500, "text/plain; charset=utf-8", b"upstream failed")
        if path == "/bing/v7.0/search":
            if self.headers.get("Ocp-Apim-Subscription-Key") != "bing-key":
                return self._send(401, "application/json", b'{"error": "bad key"}')
            return self._json(200, BING_JSON)
        if path == "/page.html":
            return self._send(200, "text/html; charset=utf-8", PAGE_HTML)
        if path == "/latin.html":
            return self._send(200, "text/html; charset=iso-8859-1", LATIN_HTML.encode("iso-8859-1"))
        if path == "/plain.txt":
            return self._send(200, "text/plain; charset=utf-8", b"line one\nline two\n")
        if path == "/data.json":
            return self._send(200, "application/json", b'{"ok": true}')
        if path == "/binary.bin":
            return self._send(200, "application/octet-stream", BINARY_BODY)
        if path == "/large.txt":
            return self._send(200, "text/plain; charset=utf-8", LARGE_TEXT.encode())
        if path == "/empty.html":
            return self._send(200, "text/html; charset=utf-8", b"<html><body></body></html>")
        if path == "/redirect-same":
            return self._redirect("/page.html")
        if path == "/redirect-other":
            return self._redirect("http://example.invalid/page.html")
        if path == "/redirect-loop":
            return self._redirect("/redirect-loop")
        return self._send(404, "text/plain; charset=utf-8", b"not found")

    def do_POST(self):  # noqa: N802
        parts = urlsplit(self.path)
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length)
        self._record("POST", parts, body)
        path = parts.path
        if path == "/tavily/search":
            payload = json.loads(body or b"{}")
            if payload.get("api_key") != "tavily-key":
                return self._send(401, "application/json", b'{"error": "bad key"}')
            return self._json(200, TAVILY_JSON)
        if path == "/tavily/badjson":
            return self._send(200, "text/html; charset=utf-8", b"<html>not json</html>")
        if path == "/serper/search":
            if self.headers.get("X-API-KEY") != "serper-key":
                return self._send(401, "application/json", b'{"error": "bad key"}')
            return self._json(200, SERPER_JSON)
        if path == "/deepseek/search":
            if self.headers.get("Authorization") != "Bearer deepseek-key":
                return self._send(401, "application/json", b'{"error": "bad key"}')
            return self._json(200, DEEPSEEK_JSON)
        if path == "/deepseek/fetch":
            if self.headers.get("Authorization") != "Bearer fetch-key":
                return self._json(401, {"error": {"message": "Authentication Fails"}})
            return self._json(200, {"title": "DeepSeek Rendered", "content": "# Heading\n\nRendered by DeepSeek."})
        if path == "/deepseek/large":
            return self._json(200, {"title": "Large", "content": LARGE_TEXT})
        if path == "/deepseek/error":
            return self._json(402, {"error": {"message": "Insufficient Balance"}})
        return self._send(404, "text/plain; charset=utf-8", b"not found")

    def _record(self, method, parts, body):
        raw_json = None
        if body:
            try:
                raw_json = json.loads(body.decode("utf-8"))
            except (UnicodeDecodeError, ValueError):
                raw_json = None
        type(self).calls.append(
            {
                "method": method,
                "path": parts.path,
                "query": parts.query,
                "body": raw_json,
                "authorization": self.headers.get("Authorization"),
                "x_api_key": self.headers.get("X-API-KEY"),
                "ocp_key": self.headers.get("Ocp-Apim-Subscription-Key"),
            }
        )

    def _json(self, status, payload):
        return self._send(
            status, "application/json; charset=utf-8", json.dumps(payload).encode("utf-8")
        )

    def _send(self, status, content_type, body):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _redirect(self, location):
        self.send_response(302)
        self.send_header("Location", location)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def handle_one_request(self):
        try:
            super().handle_one_request()
        except (ConnectionResetError, ConnectionAbortedError):
            self.close_connection = True

    def log_message(self, *args):
        return


def _normalize(value, base, persisted=None):
    if isinstance(value, dict):
        return {
            key: (0 if key == "duration_ms" else _normalize(item, base, persisted))
            for key, item in value.items()
        }
    if isinstance(value, list):
        return [_normalize(item, base, persisted) for item in value]
    if isinstance(value, str):
        text = value.replace(base, "<base>")
        if persisted and persisted in text:
            suffix = Path(persisted).suffix
            text = text.replace(persisted, f"<out>/<file>{suffix}")
        return text
    return value


def _normalize_calls(calls, base):
    return [{**call, "body": _normalize(call["body"], base, None)} for call in calls]


def backend_cases(base_url):
    search_out = []
    fetch_out = []

    def search_case(label, route, *, provider, api_key, args, max_tokens=25000):
        _ServerHandler.calls.clear()
        with tempfile.TemporaryDirectory() as tmp:
            tool = make_web_search_tool(
                max_tokens=max_tokens,
                output_directory=Path(tmp),
                timeout=5,
                search_provider=provider,
                api_key=api_key,
                base_url=base_url + route,
            )
            result = tool(**args)
            persisted = result.get("persisted_path")
            record = {
                "label": label,
                "route": route,
                "provider": provider,
                "api_key": api_key,
                "args": args,
                "max_tokens": max_tokens,
                "expected": _normalize(result, base_url, persisted),
                "calls": _normalize_calls(list(_ServerHandler.calls), base_url),
            }
            if persisted:
                record["persisted_suffix"] = Path(persisted).suffix
                record["persisted_text"] = Path(persisted).read_text(encoding="utf-8")
            search_out.append(record)

    search_case("ddg basic", "/ddg/", provider="duckduckgo", api_key="", args={"query": "react 19"})
    search_case("ddg empty", "/ddg/empty", provider="duckduckgo", api_key="", args={"query": "nothing at all"})
    search_case("ddg challenge", "/ddg/challenge", provider="duckduckgo", api_key="", args={"query": "react 19"})
    search_case("ddg server error", "/ddg/broken", provider="duckduckgo", api_key="", args={"query": "react 19"})
    search_case("ddg many clamped", "/ddg/many", provider="duckduckgo", api_key="", args={"query": "items", "num_results": 100})
    search_case(
        "tavily deep",
        "/tavily/search",
        provider="tavily",
        api_key="tavily-key",
        args={"query": "react 19", "search_type": "deep"},
    )
    search_case("serper", "/serper/search", provider="serper", api_key="serper-key", args={"query": "react 19"})
    search_case("bing", "/bing/v7.0/search", provider="bing", api_key="bing-key", args={"query": "react 19"})
    search_case("deepseek", "/deepseek/search", provider="deepseek", api_key="deepseek-key", args={"query": "react 19"})
    search_case("deepsearch alias", "/deepseek/search", provider="deepsearch", api_key="deepseek-key", args={"query": "react 19"})
    search_case("tavily bad json", "/tavily/badjson", provider="tavily", api_key="tavily-key", args={"query": "react 19"})
    search_case("tavily wrong key", "/tavily/search", provider="tavily", api_key="wrong", args={"query": "react 19"})
    search_case("missing key", "/tavily/search", provider="tavily", api_key="", args={"query": "react 19"})
    search_case("unknown provider", "/ddg/", provider="altavista", api_key="", args={"query": "react 19"})
    search_case(
        "allowed domain",
        "/ddg/",
        provider="duckduckgo",
        api_key="",
        args={"query": "react 19", "allowed_domains": ["https://example.com/docs"]},
    )
    search_case(
        "blocked domain",
        "/ddg/",
        provider="duckduckgo",
        api_key="",
        args={"query": "react 19", "blocked_domains": ["example.com"]},
    )
    search_case(
        "context truncated",
        "/ddg/many",
        provider="duckduckgo",
        api_key="",
        args={"query": "items", "num_results": 20, "context_max_characters": 500},
    )
    search_case(
        "persist large",
        "/ddg/many",
        provider="duckduckgo",
        api_key="",
        args={"query": "items", "num_results": 20},
        max_tokens=200,
    )

    def fetch_case(label, route, *, provider="builtin", api_key="", base_route=None, max_tokens=25000):
        _ServerHandler.calls.clear()
        if provider in ("deepseek", "deepsearch"):
            fetch_limits.configure(
                fetch_limits.BackendSettings(
                    provider,
                    api_key,
                    base_url + (base_route or route),
                )
            )
        else:
            fetch_limits.reset()
        with tempfile.TemporaryDirectory() as tmp:
            tool = make_web_fetch_tool(
                max_tokens=max_tokens,
                output_directory=Path(tmp),
                timeout=5,
            )
            result = tool(base_url + route)
            persisted = result.get("persisted_path")
            record = {
                "label": label,
                "route": route,
                "provider": provider,
                "api_key": api_key,
                "base_route": base_route or route,
                "max_tokens": max_tokens,
                "expected": _normalize(result, base_url, persisted),
                "calls": _normalize_calls(list(_ServerHandler.calls), base_url),
            }
            if persisted:
                record["persisted_suffix"] = Path(persisted).suffix
                record["persisted_b64"] = base64.b64encode(Path(persisted).read_bytes()).decode("ascii")
            fetch_out.append(record)

    fetch_case("html page", "/page.html")
    fetch_case("latin1 page", "/latin.html")
    fetch_case("plain text", "/plain.txt")
    fetch_case("json", "/data.json")
    fetch_case("binary", "/binary.bin")
    fetch_case("large page", "/large.txt", max_tokens=200)
    fetch_case("empty html", "/empty.html")
    fetch_case("redirect same host", "/redirect-same")
    fetch_case("redirect other host", "/redirect-other")
    fetch_case("redirect loop", "/redirect-loop")
    fetch_case("missing page", "/missing")
    fetch_case(
        "deepseek fetch",
        "/page.html",
        provider="deepseek",
        api_key="fetch-key",
        base_route="/deepseek/fetch",
    )
    fetch_case(
        "deepseek large",
        "/page.html",
        provider="deepseek",
        api_key="fetch-key",
        base_route="/deepseek/large",
        max_tokens=200,
    )
    fetch_case(
        "deepseek error",
        "/page.html",
        provider="deepseek",
        api_key="fetch-key",
        base_route="/deepseek/error",
    )
    fetch_case(
        "deepseek missing key",
        "/page.html",
        provider="deepseek",
        api_key="",
        base_route="/deepseek/fetch",
    )
    fetch_case(
        "deepsearch alias",
        "/page.html",
        provider="deepsearch",
        api_key="fetch-key",
        base_route="/deepseek/fetch",
    )
    fetch_limits.reset()
    search_limits.reset()
    return search_out, fetch_out


def main() -> None:
    server = ThreadingHTTPServer(("127.0.0.1", 0), _ServerHandler)
    base = f"http://127.0.0.1:{server.server_address[1]}"
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        search_backend, fetch_backend = backend_cases(base)
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
    payload = {
        "_source": "fixtures/gen_web_backends.py - both web tools against a localhost mock server",
        "ddg_markup": {
            "results": DDG_HTML,
            "empty": EMPTY_HTML,
            "challenge": CHALLENGE_HTML,
        },
        "search_backend_cases": search_backend,
        "fetch_backend_cases": fetch_backend,
    }
    text = json.dumps(payload, ensure_ascii=False, indent=1)
    (HERE / "web_backends.json").write_text(text, encoding="utf-8")
    print("wrote web_backends.json", len(text), "bytes")


if __name__ == "__main__":
    main()
