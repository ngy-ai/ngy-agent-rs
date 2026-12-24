"""Dump the two network backends the tools page configures.

`web_search_config` and `web_fetch_config` are rows in `settings`, but the answer the
page prints is not the row: it is the row run through `_load_web_search_config` /
`_load_web_fetch_config` in `routes/admin_api.py`, which canonicalises the provider id,
drops one it cannot call, and falls back to `.env` when no row exists. Three of those
rules are invisible on screen until the wrong backend runs a task:

* a stored row **owns all three fields**, so `.env` cannot lend it a key;
* an id outside the provider table degrades to the keyless default instead of failing
  every call;
* an alias (`deepsearch`) is stored and displayed as its canonical id (`deepseek`).

So this asks the real loaders, with `commons.state.monitor_store` pointed at one
throwaway database per case. Each case is separate for the usual reason: "row absent"
and "row present but unreadable" are the two halves of the fallback.

Run from the repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_web_backends.py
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

# Taken from the working directory, not from this file: the file lives under a
# junction (`<repo>/rust` -> the Rust repo), so resolving it walks out of the
# repository entirely.
ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

import dao.base  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

# Every variable the two loaders read. All six are cleared before each case, so a
# case that says nothing about the environment really means an empty one.
ENV_KEYS = (
    "WEB_SEARCH_PROVIDER",
    "WEB_SEARCH_API_KEY",
    "WEB_SEARCH_BASE_URL",
    "WEB_FETCH_PROVIDER",
    "WEB_FETCH_API_KEY",
    "WEB_FETCH_BASE_URL",
)

# `settings.key` → the string the row holds. A key that is absent is simply missing
# from the dict, which is what "never configured" looks like to the loaders.
CASES: list[dict[str, Any]] = [
    {
        "label": "nothing stored, no environment",
        "settings": {},
        "env": {},
    },
    {
        # `.env` is the whole answer here, and the values are padded so the strip
        # shows up in the result.
        "label": "search backend from the environment",
        "settings": {},
        "env": {
            "WEB_SEARCH_PROVIDER": "  tavily  ",
            "WEB_SEARCH_API_KEY": " tvly-1 ",
            "WEB_SEARCH_BASE_URL": " https://gateway.example/v1 ",
        },
    },
    {
        # `canonical_name` lower-cases, so an alias in any spelling lands on one id.
        "label": "search alias in the environment",
        "settings": {},
        "env": {"WEB_SEARCH_PROVIDER": " DeepSearch ", "WEB_SEARCH_API_KEY": "k"},
    },
    {
        # A backend the table does not know: the loader keeps the key and endpoint
        # but names the keyless default, because that is the one that can run.
        "label": "search environment naming an unknown backend",
        "settings": {},
        "env": {
            "WEB_SEARCH_PROVIDER": "serpapi",
            "WEB_SEARCH_API_KEY": "k",
            "WEB_SEARCH_BASE_URL": "https://elsewhere.example",
        },
    },
    {
        # A blank variable is "not set" to `env_backend`, not a backend called "".
        "label": "search environment with a blank backend",
        "settings": {},
        "env": {"WEB_SEARCH_PROVIDER": "   ", "WEB_SEARCH_API_KEY": "k"},
    },
    {
        "label": "search row stored",
        "settings": {
            "web_search_config": json.dumps(
                {
                    "provider": "deepseek",
                    "api_key": "  sk-search  ",
                    "base_url": " https://gateway.example/search ",
                }
            )
        },
        "env": {},
    },
    {
        # The alias is canonicalised before the answer is built, so the page never
        # shows a name its own dropdown cannot select.
        "label": "search row storing an alias",
        "settings": {
            "web_search_config": json.dumps({"provider": "DEEPSEARCH", "api_key": "k"})
        },
        "env": {},
    },
    {
        "label": "search row naming an unknown backend",
        "settings": {
            "web_search_config": json.dumps({"provider": "serpapi", "api_key": "k"})
        },
        "env": {},
    },
    {
        "label": "search row with a blank backend",
        "settings": {
            "web_search_config": json.dumps({"provider": "   ", "api_key": "k"})
        },
        "env": {},
    },
    {
        # The row wins outright: the key in `.env` must not be lent to the backend
        # the row names.
        "label": "search row wins over the environment",
        "settings": {
            "web_search_config": json.dumps({"provider": "serper", "api_key": "row-key"})
        },
        "env": {"WEB_SEARCH_PROVIDER": "tavily", "WEB_SEARCH_API_KEY": "env-key"},
    },
    {
        # `_get_json_setting` answers None for broken JSON, so this reads as "never
        # saved" and the environment is the answer.
        "label": "search row broken json",
        "settings": {"web_search_config": "{not json"},
        "env": {"WEB_SEARCH_PROVIDER": "tavily", "WEB_SEARCH_API_KEY": "env-key"},
    },
    {
        # A readable JSON value that is not an object is not a backend either.
        "label": "search row not an object",
        "settings": {"web_search_config": "[1, 2]"},
        "env": {"WEB_SEARCH_PROVIDER": "bing", "WEB_SEARCH_API_KEY": "env-key"},
    },
    {
        # An empty object is a readable row: every field is "", the provider falls
        # back to the keyless default, and the source still says `database`.
        "label": "search row empty object",
        "settings": {"web_search_config": "{}"},
        "env": {"WEB_SEARCH_PROVIDER": "tavily", "WEB_SEARCH_API_KEY": "env-key"},
    },
    {
        # `str(123)` is "123", which is not a known id — the row still owns the answer.
        "label": "search row with a numeric backend",
        "settings": {"web_search_config": json.dumps({"provider": 123})},
        "env": {},
    },
    {
        # `str(x or "")`: false and 0 both mean "empty" rather than "false"/"0".
        "label": "search row with falsy fields",
        "settings": {
            "web_search_config": json.dumps({"provider": False, "api_key": 0})
        },
        "env": {},
    },
    {
        # A number that is not zero survives `str()`, so it becomes a literal key.
        "label": "search row with a numeric key",
        "settings": {
            "web_search_config": json.dumps({"provider": "tavily", "api_key": 424242})
        },
        "env": {},
    },
    {
        "label": "fetch row stored",
        "settings": {
            "web_fetch_config": json.dumps(
                {
                    "provider": "deepseek",
                    "api_key": "  sk-fetch  ",
                    "base_url": " https://gateway.example/fetch ",
                }
            )
        },
        "env": {},
    },
    {
        "label": "fetch row storing an alias",
        "settings": {
            "web_fetch_config": json.dumps({"provider": "DeepSearch", "api_key": "k"})
        },
        "env": {},
    },
    {
        # No such fetcher: the local implementation is the one that cannot fail to
        # exist, so a hand-edited row degrades to it.
        "label": "fetch row naming an unknown backend",
        "settings": {"web_fetch_config": json.dumps({"provider": "jina"})},
        "env": {},
    },
    {
        "label": "fetch row wins over the environment",
        "settings": {"web_fetch_config": json.dumps({"provider": "builtin"})},
        "env": {"WEB_FETCH_PROVIDER": "deepseek", "WEB_FETCH_API_KEY": "env-key"},
    },
    {
        "label": "fetch backend from the environment",
        "settings": {},
        "env": {
            "WEB_FETCH_PROVIDER": "deepseek",
            "WEB_FETCH_API_KEY": " sk-env ",
            "WEB_FETCH_BASE_URL": "https://gateway.example/fetch",
        },
    },
    {
        "label": "fetch environment naming an unknown backend",
        "settings": {},
        "env": {
            "WEB_FETCH_PROVIDER": "jina",
            "WEB_FETCH_API_KEY": "k",
            "WEB_FETCH_BASE_URL": " https://elsewhere.example ",
        },
    },
    {
        "label": "fetch row empty object",
        "settings": {"web_fetch_config": "{}"},
        "env": {},
    },
    {
        "label": "fetch row broken json",
        "settings": {"web_fetch_config": "}{"},
        "env": {"WEB_FETCH_PROVIDER": "deepseek", "WEB_FETCH_API_KEY": "env-key"},
    },
]

# The write route (`PUT /api/admin/web-search` / `web-fetch`): what the helpers
# accept, canonicalise, store and reject. One fresh database per case, because
# "the rejected write stored nothing" is half of the contract.
WRITE_CASES: list[dict[str, str]] = [
    {
        "label": "search save canonicalises the alias and trims",
        "kind": "search",
        "provider": " DeepSearch ",
        "api_key": "  sk-1  ",
        "base_url": " https://gateway.example/search ",
    },
    {
        "label": "search save rejects an unknown provider",
        "kind": "search",
        "provider": "google",
        "api_key": "",
        "base_url": "",
    },
    {
        "label": "search save rejects a non-http endpoint",
        "kind": "search",
        "provider": "tavily",
        "api_key": "k",
        "base_url": "ftp://example.com",
    },
    {
        "label": "search save accepts an empty endpoint",
        "kind": "search",
        "provider": "duckduckgo",
        "api_key": "   ",
        "base_url": "   ",
    },
    {
        "label": "fetch save canonicalises the alias and trims",
        "kind": "fetch",
        "provider": "DeepSearch",
        "api_key": "  sk-2  ",
        "base_url": " https://gateway.example/fetch ",
    },
    {
        "label": "fetch save rejects an unknown provider",
        "kind": "fetch",
        "provider": "tavily",
        "api_key": "",
        "base_url": "",
    },
    {
        "label": "fetch save rejects a non-http endpoint",
        "kind": "fetch",
        "provider": "deepseek",
        "api_key": "k",
        "base_url": "ftp://example.com",
    },
    {
        "label": "fetch save accepts an empty endpoint",
        "kind": "fetch",
        "provider": "builtin",
        "api_key": "   ",
        "base_url": "   ",
    },
]


def provider_table(module: Any) -> dict[str, Any]:
    """The provider table, in the order the dropdown shows it."""
    providers = module.PROVIDERS
    return {
        "supported": list(module.SUPPORTED),
        "providers": [
            {
                "name": provider.name,
                "endpoint": provider.endpoint,
                "needs_key": provider.needs_key,
            }
            for provider in providers.values()
        ],
    }


def answer(admin_api: Any) -> dict[str, Any]:
    """Ask the two loaders, exactly as startup asks them."""
    search, search_source = admin_api._load_web_search_config()
    fetch, fetch_source = admin_api._load_web_fetch_config()
    return {
        "search": {
            "provider": search.provider,
            "api_key": search.api_key,
            "base_url": search.base_url,
            "source": search_source,
        },
        "fetch": {
            "provider": fetch.provider,
            "api_key": fetch.api_key,
            "base_url": fetch.base_url,
            "source": fetch_source,
        },
    }


def write_answer(
    admin_api: Any, state_module: Any, store: Any, case: dict[str, str]
) -> dict[str, Any]:
    """Run one `PUT` through the route's own validation helpers and store."""
    kind = case["kind"]
    try:
        if kind == "search":
            provider = admin_api._checked_web_search_provider(case["provider"])
            base_url = admin_api._checked_http_endpoint(
                case["base_url"], "Search endpoint"
            )
            api_key = case["api_key"].strip()
            store.set_web_search_config(provider, api_key, base_url)
            backend, source = admin_api._load_web_search_config()
        else:
            provider = admin_api._checked_web_fetch_provider(case["provider"])
            base_url = admin_api._checked_http_endpoint(
                case["base_url"], "Fetch endpoint"
            )
            api_key = case["api_key"].strip()
            store.set_web_fetch_config(provider, api_key, base_url)
            backend, source = admin_api._load_web_fetch_config()
        return {
            "ok": True,
            "expected": {
                "provider": backend.provider,
                "api_key": backend.api_key,
                "base_url": backend.base_url,
                "source": source,
            },
        }
    except Exception as exc:  # HTTPException from the route helpers
        return {
            "ok": False,
            "status": getattr(exc, "status_code", None),
            "detail": getattr(exc, "detail", str(exc)),
        }


def with_env(values: dict[str, str]) -> dict[str, str | None]:
    """Clear all six variables, set the case's, and return what has to be put back."""
    saved = {key: os.environ.get(key) for key in ENV_KEYS}
    for key in ENV_KEYS:
        os.environ.pop(key, None)
    for key, value in values.items():
        os.environ[key] = value
    return saved


def restore_env(saved: dict[str, str | None]) -> None:
    for key, value in saved.items():
        if value is None:
            os.environ.pop(key, None)
        else:
            os.environ[key] = value


def main() -> int:
    # `ignore_cleanup_errors` because the import-time store still holds the copy of
    # the production database on Windows.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        # The app builds its own store at import time; pointing the path at a copy
        # first keeps the production database out of this script's hands.
        copy = Path(tmp) / "monitor_tasks.db"
        shutil.copyfile(ROOT / "monitor_tasks.db", copy)
        dao.base.TASK_DB_PATH = copy

        admin_api = importlib.import_module("routes.admin_api")
        state_module = importlib.import_module("commons.state")
        search_providers = importlib.import_module("agent.tools.web_search.providers")
        fetch_providers = importlib.import_module("agent.tools.web_fetch.providers")
        search_limits = importlib.import_module("agent.tools.web_search.limits")
        fetch_limits = importlib.import_module("agent.tools.web_fetch.limits")

        cases: list[dict[str, Any]] = []
        for index, case in enumerate(CASES):
            path = Path(tmp) / f"case{index}.db"
            store = _SqliteTaskStore(path)
            for key, value in case["settings"].items():
                store._conn.execute(
                    "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?)",
                    (key, value, "2026-12-11T03:00:00+00:00"),
                )
            store._conn.commit()
            state_module.monitor_store = store
            saved = with_env(case["env"])
            try:
                result = answer(admin_api)
            finally:
                restore_env(saved)
                store.close()
            cases.append(
                {
                    "label": case["label"],
                    "settings": case["settings"],
                    "env": case["env"],
                    "expected": result,
                }
            )

        write_cases: list[dict[str, Any]] = []
        for index, case in enumerate(WRITE_CASES):
            path = Path(tmp) / f"write{index}.db"
            store = _SqliteTaskStore(path)
            state_module.monitor_store = store
            saved = with_env({})
            try:
                result = write_answer(admin_api, state_module, store, case)
            finally:
                restore_env(saved)
                store.close()
            write_cases.append(
                {
                    "label": case["label"],
                    "kind": case["kind"],
                    "provider": case["provider"],
                    "api_key": case["api_key"],
                    "base_url": case["base_url"],
                    "expected": result,
                }
            )

        payload = {
            "search": provider_table(search_providers)
            | {"default_provider": search_limits.DEFAULT_PROVIDER},
            "fetch": provider_table(fetch_providers)
            | {"default_provider": fetch_limits.DEFAULT_PROVIDER},
            "cases": cases,
            "write_cases": write_cases,
        }
        out = ROOT / "rust" / "dao-rs" / "fixtures" / "web_backends.json"
        out.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {out} ({len(cases)} cases, {len(write_cases)} write cases)")
        return 0


if __name__ == "__main__":
    raise SystemExit(main())
