"""Capture the web tools' pure logic from the real Python functions.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_web_tools.py

Everything here calls the real Python functions: `parse_url`, `html_to_text`,
`parse_request`, `render_results`, `SearchHit.build`, `duckduckgo.parse_results`,
`extract_content` and `PermissionBroker`; `gen_web_backends.py` records the live
mock-server receipts separately.
"""

from __future__ import annotations

import base64
import json
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.web_fetch.extract import extract_content  # noqa: E402
from agent.tools.web_fetch.fetch import FetchedPage  # noqa: E402
from agent.tools.web_fetch.html_text import html_to_text  # noqa: E402
from agent.tools.permissions import PermissionBroker, PermissionMode  # noqa: E402
from agent.tools.web_search.duckduckgo import (  # noqa: E402
    looks_like_challenge,
    parse_results,
    unwrap,
)
from agent.tools.web_search.hits import SearchHit  # noqa: E402
from agent.tools.web_search.query import parse_request  # noqa: E402
from agent.tools.web_search.render import render_results  # noqa: E402
from agent.tools.web_urls import UrlError, parse_url  # noqa: E402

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
BINARY_BODY = b"\x00\x01\x02BINARY"


def url_cases():
    long_url = "https://example.com/" + "a" * 5000
    values = [
        "  https://example.com/a  ",
        "https://example.com/a#section",
        "https://example.com/search?q=hello world",
        "https://example.com",
        "https://Example.COM./a",
        "https://example.com:443/a",
        "https://example.com:8443/a",
        "http://example.com:443/a",
        "https://example.com:80/a",
        "http://[::1]:8080/a",
        "https://example.com/a?x=1#frag",
        "",
        "   ",
        "example.com",
        "http://",
        "http:///x",
        "http:example.com",
        "//example.com/a",
        "ftp://example.com/x",
        "file:///etc/passwd",
        "http://user:pw@example.com/",
        "http://example.com/a\nb",
        "http://example.com:/",
        "http://example.com:abc/",
        "http://[bad",
        "http://a]b/",
        "http://[::1]x/",
        "http://[]/",
        "http://[zz]/",
        "http://[::1]:x/",
        long_url,
        None,
        123,
    ]
    cases = []
    for value in values:
        try:
            target = parse_url(value)
            expected = {
                "ok": True,
                "url": target.url,
                "scheme": target.scheme,
                "host": target.host,
                "authority": target.authority,
                "origin": target.origin,
            }
        except UrlError as exc:
            expected = {"error": exc.to_dict()}
        cases.append({"input": value, "expected": expected})
    return cases


def html_cases():
    cases = [
        ("headings", "<h2>Title</h2><p>One</p><p>Two</p><hr>", ""),
        ("nested lists", "<ol><li>one</li><li>two<ul><li>two-a</li></ul></li></ol>", ""),
        (
            "links",
            '<p><a href="/docs">Docs</a> and <a href="guide">Guide</a></p>',
            "https://example.com/a/b",
        ),
        (
            "unfetchable links",
            '<p><a href="mailto:x@example.com">mail</a> '
            '<a href="#top">top</a> <a href="javascript:void(0)">js</a></p>',
            "",
        ),
        ("code block", "<pre>if x:\n    y()</pre>", ""),
        ("inline code", "<p>call <code>f()</code> now</p>", ""),
        ("empty emphasis", "<p>a<b></b> b</p>", ""),
        (
            "hidden and scripted",
            "<body><script>var x = 1;</script><div hidden>nope</div>"
            '<p aria-hidden="true">nope</p><p>kept</p></body>',
            "",
        ),
        (
            "site chrome",
            "<body><nav><a href='/a'>Menu</a></nav>"
            '<div role="navigation">Sidebar</div>'
            "<main><p>Article</p></main>"
            "<footer>© 2026 Example</footer></body>",
            "",
        ),
        (
            "table",
            "<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>",
            "",
        ),
        ("entities", "<p>a &amp; b &lt;c&gt; &#8212; d</p>", ""),
        (
            "title heading",
            "<html><head><title>My Page</title></head><body><p>Body</p></body></html>",
            "",
        ),
        (
            "existing heading",
            "<html><head><title>Example Domain</title></head>"
            "<body><h1>Example Domain</h1></body></html>",
            "",
        ),
        ("svg title", "<body><svg><title>icon</title><path/></svg><p>after</p></body>", ""),
        ("unclosed", "<div><p>one<p>two", ""),
        ("empty", "", ""),
        (
            "image",
            '<p><img src="/pic.png" alt="Picture"> <img alt="Only alt"></p>',
            "https://example.com/a/b",
        ),
        (
            "full page",
            PAGE_HTML.decode("utf-8"),
            "http://example.test/page.html",
        ),
    ]
    output = []
    for label, markup, base_url in cases:
        page = html_to_text(markup, base_url=base_url)
        output.append(
            {
                "label": label,
                "markup": markup,
                "base_url": base_url,
                "expected": {"text": page.text, "title": page.title},
            }
        )
    return output


def query_cases():
    cases = [
        {"query": "  react   19 "},
        {
            "query": "react 19",
            "allowed_domains": ["https://Example.COM/docs", "*.foo.com", "example.com"],
            "num_results": "3",
            "search_type": "DEEP",
            "context_max_characters": "1",
        },
        {"query": "x y", "blocked_domains": "example.com"},
        {"query": "x y", "allowed_domains": ["a.com"], "blocked_domains": ["b.com"]},
        {"query": ""},
        {"query": "a"},
        {"query": "   "},
        {"query": None},
        {"query": 123},
        {"query": "x" * 1001},
        {"query": "x y", "num_results": True},
        {"query": "x y", "num_results": "nope"},
        {"query": "x y", "num_results": 100},
        {"query": "x y", "num_results": 0},
        {"query": "x y", "search_type": "sideways"},
        {"query": "x y", "search_type": 3},
        {"query": "x y", "allowed_domains": ["bad domain"]},
        {"query": "x y", "allowed_domains": 3},
        {"query": "x y", "context_max_characters": 70000},
        {"query": "x y", "context_max_characters": 1},
        {"query": "x y", "allowed_domains": []},
    ]
    output = []
    for args in cases:
        try:
            request = parse_request(
                args.get("query"),
                allowed_domains=args.get("allowed_domains"),
                blocked_domains=args.get("blocked_domains"),
                num_results=args.get("num_results"),
                search_type=args.get("search_type"),
                context_max_characters=args.get("context_max_characters"),
            )
            expected = {
                "request": {
                    "query": request.query,
                    "num_results": request.num_results,
                    "search_type": request.search_type,
                    "allowed_domains": list(request.allowed_domains),
                    "blocked_domains": list(request.blocked_domains),
                    "context_max_characters": request.context_max_characters,
                }
            }
        except Exception as exc:  # WebSearchError
            expected = {"error": exc.to_dict()}
        output.append({"label": json.dumps(args, ensure_ascii=False), "args": args, "expected": expected})
    return output


def hit_cases():
    raw = [
        ("normal", "React 19", "https://react.dev/x", "Latest release"),
        ("collapse", "  React\n\t19  ", "https://react.dev/x", "  many   spaces  "),
        ("long", "T" * 250, "https://example.com/x", "S" * 600),
        ("empty title", "", "https://example.com/x", "snippet"),
        ("no url", "No URL", "", "snippet"),
        ("javascript url", "JS", "javascript:void(0)", "snippet"),
        ("numeric fields", 123, "https://example.com/x", 456),
    ]
    out = []
    for label, title, url, snippet in raw:
        hit = SearchHit.build(title, url, snippet)
        out.append(
            {
                "label": label,
                "title": title,
                "url": url,
                "snippet": snippet,
                "expected": hit.to_dict() if hit is not None else None,
            }
        )
    return out


def render_cases():
    hits = [
        SearchHit("React 19 release", "https://react.dev/blog/react-19", "The latest React is 19.2."),
        SearchHit("Docs", "https://docs.example.com/guide", "Guide text"),
        SearchHit("No snippet", "https://example.com/none", ""),
    ]
    many = [
        SearchHit(f"Item {index}", f"https://example.com/item/{index}", "A snippet with some words in it.")
        for index in range(10)
    ]
    cases = [
        ("two hits", "react 19", "duckduckgo", hits, 10000),
        ("no snippets", "docs", "duckduckgo", hits[2:], 10000),
        ("small cap", "react 19", "duckduckgo", hits, 120),
        ("many dropped", "items", "duckduckgo", many, 500),
    ]
    out = []
    for label, query, provider, case_hits, cap in cases:
        rendered = render_results(query, provider, case_hits, max_characters=cap)
        out.append(
            {
                "label": label,
                "query": query,
                "provider": provider,
                "hits": [hit.to_dict() for hit in case_hits],
                "max_characters": cap,
                "expected": {
                    "content": rendered.content,
                    "hits": [hit.to_dict() for hit in rendered.hits],
                    "dropped": rendered.dropped,
                },
            }
        )
    return out


def duckduckgo_cases():
    cases = [
        ("results", DDG_HTML),
        ("empty", EMPTY_HTML),
        ("challenge", CHALLENGE_HTML),
    ]
    out = []
    for label, markup in cases:
        out.append(
            {
                "label": label,
                "markup": markup,
                "expected": {
                    "hits": [hit.to_dict() for hit in parse_results(markup)],
                    "challenge": looks_like_challenge(markup),
                },
            }
        )
    hrefs = [
        "//duckduckgo.com/l/?uddg=https%3A%2F%2Freact.dev%2Fblog%2Freact-19&rut=abc",
        "https://docs.example.com/guide",
        "/l/?uddg=https%3A%2F%2Fexample.com",
        "javascript:void(0)",
        "",
    ]
    return {
        "parse_cases": out,
        "unwrap_cases": [{"href": href, "expected": unwrap(href)} for href in hrefs],
    }


def extract_cases():
    raw = [
        ("html utf-8", "text/html; charset=utf-8", PAGE_HTML, "http://example.test/page.html", ""),
        ("html latin1", "text/html; charset=iso-8859-1", LATIN_HTML.encode("iso-8859-1"), "http://example.test/latin", ""),
        ("html bom", "text/html", b"\xef\xbb\xbf<html><head><title>BOM</title></head><body><p>ok</p></body></html>", "http://example.test/bom", ""),
        ("html sniff", "", b"<!doctype html><html><body><p>sniffed</p></body></html>", "http://example.test/sniff", ""),
        ("html utf16le bom", "text/html", b"\xff\xfe" + "<html><body><p>hi</p></body></html>".encode("utf-16-le"), "http://example.test/u16", ""),
        ("plain", "text/plain; charset=utf-8", b"line one\nline two\n", "http://example.test/plain", ""),
        ("json", "application/json", b'{"ok": true}', "http://example.test/j", ""),
        ("binary", "application/octet-stream", BINARY_BODY, "http://example.test/bin", ""),
        ("nul text", "text/plain", b"a\x00b", "http://example.test/nul", ""),
        ("no type text", "", b"plain words", "http://example.test/t", ""),
        ("deepseek markdown", "text/markdown; charset=utf-8", b"# Heading\n\nRendered.", "http://example.test/ds", "DeepSeek Rendered"),
    ]
    out = []
    for label, content_type, body, url, page_title in raw:
        page = FetchedPage(
            requested_url=url,
            url=url,
            status=200,
            reason="OK",
            content_type=content_type,
            body=body,
            body_truncated=False,
            elapsed_ms=0,
            redirects=0,
            provider="deepseek" if page_title else "builtin",
            title=page_title,
        )
        extracted = extract_content(page)
        out.append(
            {
                "label": label,
                "content_type": content_type,
                "body_b64": base64.b64encode(body).decode("ascii"),
                "url": url,
                "page_title": page_title,
                "expected": {
                    "kind": extracted.kind,
                    "text": extracted.text,
                    "title": extracted.title,
                    "media_type": extracted.media_type,
                    "encoding": extracted.encoding,
                },
            }
        )
    return out


def permission_cases():
    raw = [
        ("search", "web_search", {"query": "react 19"}),
        ("fetch", "web_fetch", {"url": "https://example.com/a?x=1"}),
        ("search without query", "web_search", {}),
    ]
    out = []
    for label, tool, arguments in raw:
        events = []
        broker = PermissionBroker(
            mode=PermissionMode.ASK,
            wait_seconds=0.05,
            emit=lambda category, title, data: events.append((category, title, data)),
        )
        broker.check(tool, "read", arguments)
        requests = [data for category, _, data in events if category == "permission_request"]
        expected = None
        if requests:
            expected = {
                key: value
                for key, value in requests[0].items()
                if key not in ("request_id", "created_at", "timeout_seconds")
            }
        out.append(
            {
                "label": label,
                "tool": tool,
                "args": arguments,
                "expected": expected,
            }
        )
    return out


def main() -> None:
    payload = {
        "_source": "fixtures/gen_web_tools.py - real pure web_search/web_fetch helpers",
        "url_cases": url_cases(),
        "html_cases": html_cases(),
        "query_cases": query_cases(),
        "hit_cases": hit_cases(),
        "render_cases": render_cases(),
        "duckduckgo": duckduckgo_cases(),
        "extract_cases": extract_cases(),
        "permission_cases": permission_cases(),
    }
    text = json.dumps(payload, ensure_ascii=False, indent=1)
    (HERE / "web_tools.json").write_text(text, encoding="utf-8")
    print("wrote web_tools.json", len(text), "bytes")


if __name__ == "__main__":
    main()
