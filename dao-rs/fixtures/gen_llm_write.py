"""Dump what the provider and model **write** routes accept, reject and store.

`gen_overview.py` pins the rows the two lists return. This half is about
`POST` / `PUT` / `DELETE` on `/api/providers` and `/api/models`, where the
interesting part is that the route does work the schema cannot:

* **A protocol has to have an adapter.** `_protocol` canonicalises the spelling
  (`claude` → `anthropic`, `Ollama` → `openai`, `OpenAI-Compatible` → `openai`)
  and then refuses anything outside `SUPPORTED_PROVIDERS` with a 400.
* **One endpoint is one request budget.** Two rows with the same canonical
  protocol *and* the same normalised URL are refused — and the normalisation is
  why "openai with no URL" and "openai with the default Ollama URL" collide.
* **Every field of a provider update has its own idea of `null`.** `name` and
  `api_key` keep the old value, `protocol` resets to `openai`, `base_url` is
  cleared, `rpm_limit` becomes `0`. A model update treats `null` as "unchanged"
  everywhere. Both are recorded rather than reasoned about.
* **A provider with models cannot be deleted** (409 with the count), and an
  update that names an unknown provider is a 400 that arrives *before* the 404
  for an unknown model.

Each case runs the real router through a `TestClient` against a fresh temporary
database seeded through the same routes. Ids and clocks are masked (`<generated>`,
`<target>`, `<stamp>`); the stored API key is recorded as `<key:N>` — its length
is what the write path has to preserve, and the value has no business being in a
repository fixture.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_llm_write.py
"""

from __future__ import annotations

import json
import sys
import tempfile

from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi.testclient import TestClient  # noqa: E402

import main  # noqa: E402
from commons import state  # noqa: E402
from commons.schemas.llm import ModelItemResponse, ProviderItemResponse  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("llm_write.json")

PROVIDER_FIELDS = list(ProviderItemResponse.model_fields)
MODEL_FIELDS = list(ModelItemResponse.model_fields)

# The response carries the key back (`ProviderItemResponse.api_key`); this port
# never reads it, so the comparison leaves it out on both sides.
PROVIDER_OMITS = ["api_key"]

# Four endpoints, chosen so the collision rules have something to collide with:
# `Local` is `openai` with no URL, which normalises to the same bucket as an
# explicit `http://127.0.0.1:12434/v1`.
SEED_PROVIDERS = [
    {
        "name": "Seed",
        "protocol": "openai",
        "base_url": "http://127.0.0.1:9999/v1",
        "api_key": "key-1",
        "rpm_limit": 0,
    },
    {
        "name": "Other",
        "protocol": "anthropic",
        "base_url": "https://api.anthropic.com",
        "api_key": "key-22",
        "rpm_limit": 30,
    },
    {"name": "Spare", "protocol": "gemini", "base_url": "", "api_key": "", "rpm_limit": 0},
    {"name": "Local", "protocol": "openai", "base_url": "", "api_key": "", "rpm_limit": 0},
]

# Each names a seeded provider by index; the id is filled in after seeding.
SEED_MODELS = [
    {"name": "seed-model", "provider_index": 0},
    {"name": "other-model", "provider_index": 1},
]

cases: list[dict] = []


def masked_provider(row) -> dict:
    """A provider row as SQLite holds it, with the key reduced to its length."""
    return {
        "provider_id": None,  # filled by the caller
        "name": row["name"],
        "protocol": row["protocol"],
        "base_url": row["base_url"],
        "api_key": f"<key:{len(row['api_key'])}>",
        "rpm_limit": row["rpm_limit"],
        "created_at": row["created_at"],
        "updated_at": row["updated_at"],
    }


def stored_provider(store: _SqliteTaskStore, provider_id: str | None, generated: bool):
    if provider_id is None:
        return None
    row = store._conn.execute(
        "SELECT * FROM providers WHERE provider_id = ?", (provider_id,)
    ).fetchone()
    if row is None:
        return None
    value = masked_provider(row)
    value["provider_id"] = "<generated>" if generated else "<target>"
    return value


def provider_symbol(value: str, provider_ids: list[str]) -> str:
    """A seeded provider id as the symbol the fixture can carry."""
    for symbol, index in (("<seed>", 0), ("<other>", 1), ("<spare>", 2), ("<local>", 3)):
        if value == provider_ids[index]:
            return symbol
    return value


def stored_model(
    store: _SqliteTaskStore,
    model_id: str | None,
    generated: bool,
    provider_ids: list[str],
):
    if model_id is None:
        return None
    row = store._conn.execute(
        "SELECT model_id, name, provider_id, supports_tool_calls, supports_image_input,"
        " thinking_mode, max_input_tokens, max_output_tokens, created_at, updated_at"
        " FROM models WHERE model_id = ?",
        (model_id,),
    ).fetchone()
    if row is None:
        return None
    return {
        "model_id": "<generated>" if generated else "<target>",
        "name": row["name"],
        "provider_id": provider_symbol(row["provider_id"], provider_ids),
        "supports_tool_calls": bool(row["supports_tool_calls"]),
        "supports_image_input": bool(row["supports_image_input"]),
        "thinking_mode": bool(row["thinking_mode"]),
        "max_input_tokens": row["max_input_tokens"],
        "max_output_tokens": row["max_output_tokens"],
        "created_at": row["created_at"],
        "updated_at": row["updated_at"],
    }


def stamps(store: _SqliteTaskStore, table: str, key: str, value: str | None):
    if value is None:
        return None
    row = store._conn.execute(
        f"SELECT created_at, updated_at FROM {table} WHERE {key} = ?", (value,)
    ).fetchone()
    if row is None:
        return None
    return row["created_at"], row["updated_at"]


def masked_response(
    body: dict, kind: str, generated: bool, provider_ids: list[str]
) -> dict:
    body = dict(body)
    for key in ("created_at", "updated_at"):
        if key in body:
            body[key] = "<stamp>"
    if kind == "provider":
        id_key = "provider_id"
        body.pop("api_key", None)
    else:
        id_key = "model_id"
        # The delete route answers `{model_id, deleted}` and names no provider.
        if "provider_id" in body:
            body["provider_id"] = provider_symbol(body["provider_id"], provider_ids)
    body[id_key] = "<generated>" if generated else "<target>"
    return body


def run_case(
    kind: str,
    op: str,
    label: str,
    payload: dict,
    target: str = "seed",
) -> None:
    """One case in its own database, seeded through the routes."""
    table, key = ("providers", "provider_id") if kind == "provider" else ("models", "model_id")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        store = _SqliteTaskStore(Path(directory) / "monitor_tasks.db")
        state.monitor_store = store
        client = TestClient(main.app, raise_server_exceptions=False)
        try:
            provider_ids = [
                client.post("/api/providers", json=item).json()["provider_id"]
                for item in SEED_PROVIDERS
            ]
            model_ids = [
                client.post(
                    "/api/models",
                    json={"name": item["name"], "provider_id": provider_ids[item["provider_index"]]},
                ).json()["model_id"]
                for item in SEED_MODELS
            ]

            symbols = {
                "<seed>": provider_ids[0],
                "<other>": provider_ids[1],
                "<spare>": provider_ids[2],
                "<local>": provider_ids[3],
                # A deterministic id nothing in the database can match.
                "<missing>": "11111111-2222-4333-8444-555555555555",
            }
            targets = {
                "seed": provider_ids[0],
                "other": provider_ids[1],
                "spare": provider_ids[2],
                "local": provider_ids[3],
                "model": model_ids[0],
                "other-model": model_ids[1],
                "missing": symbols["<missing>"],
                "create": None,
            }
            target_id = targets[target]

            # The payloads carry provider symbols so the fixture stays portable;
            # the request itself gets this run's real ids.
            sent = dict(payload)
            if isinstance(sent.get("provider_id"), str) and sent["provider_id"].startswith("<"):
                sent["provider_id"] = symbols[sent["provider_id"]]

            before = stamps(store, table, key, target_id)
            expected: dict = {}
            path = "/api/providers" if kind == "provider" else "/api/models"
            if op == "create":
                response = client.post(path, json=sent)
            elif op == "update":
                response = client.put(f"{path}/{target_id}", json=sent)
            elif op == "delete":
                response = client.delete(f"{path}/{target_id}")
            else:  # pragma: no cover - the fixture is written by hand
                raise SystemExit(f"unknown op {op}")

            expected["status"] = response.status_code
            generated = False
            if response.status_code == 200:
                body = response.json()
                if op == "create":
                    generated = True
                    target_id = body["provider_id" if kind == "provider" else "model_id"]
                expected["value"] = masked_response(body, kind, generated, provider_ids)
            else:
                if response.status_code == 422:
                    detail = response.json().get("detail", [])
                    if detail:
                        expected["fields"] = sorted(
                            {str(item["loc"][-1]) for item in detail if "loc" in item}
                        )
                if response.status_code in (400, 404, 409):
                    expected["detail"] = response.json().get("detail")

            if kind == "provider":
                expected["stored"] = stored_provider(store, target_id, generated)
            else:
                expected["stored"] = stored_model(store, target_id, generated, provider_ids)
            if expected["stored"] is not None:
                expected["stored"]["created_at"] = "<stamp>"
                expected["stored"]["updated_at"] = "<stamp>"

            if before is not None and expected["stored"] is not None:
                after = stamps(store, table, key, target_id)
                if after is not None:
                    expected["created_at_kept"] = after[0] == before[0]
                    expected["updated_at_changed"] = after[1] != before[1]

            if op == "delete" and response.status_code == 200:
                second = client.delete(f"{path}/{target_id}")
                expected["second_status"] = second.status_code
                expected["second_body"] = second.json()

            cases.append(
                {
                    "kind": kind,
                    "op": op,
                    "label": label,
                    "payload": payload,
                    "target": target,
                    "expected": expected,
                }
            )
        finally:
            store._conn.close()


def generate() -> None:
    # -- providers: create ------------------------------------------------
    run_case("provider", "create", "name only collides with the default endpoint", {"name": "A"}, "create")
    run_case(
        "provider",
        "create",
        "name and a fresh base url",
        {"name": "A", "base_url": "http://127.0.0.1:1234/v1"},
        "create",
    )
    run_case(
        "provider",
        "create",
        "every field",
        {
            "name": "完整提供商",
            "protocol": "openai",
            "base_url": "https://例子.cn/v1",
            "api_key": "sk-测试-密钥",
            "rpm_limit": 120,
        },
        "create",
    )
    run_case(
        "provider",
        "create",
        "protocol spelled claude",
        {"name": "A", "protocol": "claude", "base_url": "https://claude.example"},
        "create",
    )
    run_case(
        "provider",
        "create",
        "protocol spelled Ollama",
        {"name": "A", "protocol": "Ollama", "base_url": "http://10.0.0.1:11434"},
        "create",
    )
    run_case(
        "provider",
        "create",
        "protocol spelled OpenAI-Compatible",
        {"name": "A", "protocol": "OpenAI-Compatible", "base_url": "http://10.0.0.2"},
        "create",
    )
    run_case(
        "provider",
        "create",
        "protocol bedrock is constructible but not in the form",
        {"name": "A", "protocol": "bedrock", "base_url": ""},
        "create",
    )
    run_case(
        "provider",
        "create",
        "unknown protocol",
        {"name": "A", "protocol": "mistral", "base_url": ""},
        "create",
    )
    run_case(
        "provider",
        "create",
        "anthropic compatible without a url",
        {"name": "A", "protocol": "anthropic_compatible", "base_url": ""},
        "create",
    )
    run_case(
        "provider",
        "create",
        "anthropic compatible with a url",
        {"name": "A", "protocol": "anthropic_compatible", "base_url": "https://relay.example"},
        "create",
    )
    run_case(
        "provider",
        "create",
        "rpm at the ceiling",
        {"name": "A", "base_url": "http://10.0.0.3", "rpm_limit": 6000},
        "create",
    )
    run_case(
        "provider",
        "create",
        "rpm one past the ceiling",
        {"name": "A", "base_url": "http://10.0.0.4", "rpm_limit": 6001},
        "create",
    )
    run_case(
        "provider",
        "create",
        "rpm negative",
        {"name": "A", "base_url": "http://10.0.0.5", "rpm_limit": -1},
        "create",
    )
    run_case(
        "provider",
        "create",
        "rpm as a numeric string",
        {"name": "A", "base_url": "http://10.0.0.6", "rpm_limit": "7"},
        "create",
    )
    run_case(
        "provider",
        "create",
        "base url with surrounding blanks",
        {"name": "A", "base_url": "  http://10.0.0.7/v1  "},
        "create",
    )
    run_case("provider", "create", "empty name", {"name": ""}, "create")
    run_case(
        "provider",
        "create",
        "name at the 120 ceiling",
        {"name": "名" * 120, "base_url": "http://10.0.0.8"},
        "create",
    )
    run_case("provider", "create", "name one past the ceiling", {"name": "名" * 121}, "create")
    run_case(
        "provider",
        "create",
        "base url at the 1024 ceiling",
        {"name": "A", "base_url": "http://x/" + "u" * 1015},
        "create",
    )
    run_case(
        "provider",
        "create",
        "base url one past the ceiling",
        {"name": "A", "base_url": "http://x/" + "u" * 1016},
        "create",
    )
    run_case(
        "provider",
        "create",
        "same endpoint as the seed",
        {"name": "A", "protocol": "openai", "base_url": "http://127.0.0.1:9999/v1"},
        "create",
    )
    run_case(
        "provider",
        "create",
        "same endpoint without the /v1 suffix",
        {"name": "A", "protocol": "openai", "base_url": "http://127.0.0.1:9999"},
        "create",
    )
    run_case(
        "provider",
        "create",
        "same url under another protocol",
        {"name": "A", "protocol": "anthropic", "base_url": "http://127.0.0.1:9999/v1"},
        "create",
    )

    # -- providers: update ------------------------------------------------
    run_case("provider", "update", "empty body changes nothing", {}, "other")
    run_case("provider", "update", "name only", {"name": "改过的名字"}, "other")
    run_case("provider", "update", "name explicitly null", {"name": None}, "other")
    run_case("provider", "update", "protocol null resets to openai", {"protocol": None}, "other")
    run_case("provider", "update", "protocol blank resets to openai", {"protocol": "  "}, "other")
    run_case("provider", "update", "base url null clears it", {"base_url": None}, "other")
    run_case("provider", "update", "rpm null becomes unlimited", {"rpm_limit": None}, "other")
    run_case("provider", "update", "api key null keeps the stored one", {"api_key": None}, "other")
    run_case("provider", "update", "api key replaced", {"api_key": "new-key-000"}, "other")
    run_case("provider", "update", "api key cleared", {"api_key": ""}, "other")
    run_case(
        "provider", "update", "base url trimmed", {"base_url": "  https://api.anthropic.com/  "}, "other"
    )
    run_case("provider", "update", "rpm one past the ceiling", {"rpm_limit": 6001}, "other")
    run_case("provider", "update", "unknown protocol", {"protocol": "llama"}, "other")
    run_case(
        "provider", "update", "same url under another protocol does not collide",
        {"base_url": "http://127.0.0.1:9999/v1"}, "other",
    )
    run_case(
        "provider", "update", "protocol plus url lands on the seed's endpoint",
        {"protocol": "openai", "base_url": "http://127.0.0.1:9999/v1"}, "other",
    )
    run_case(
        "provider", "update", "own endpoint is not a collision",
        {"base_url": "http://127.0.0.1:9999"}, "seed",
    )
    run_case("provider", "update", "empty name", {"name": ""}, "other")
    run_case("provider", "update", "unknown id", {"name": "x"}, "missing")

    # -- providers: delete ------------------------------------------------
    run_case("provider", "delete", "a provider with a model", {}, "other")
    run_case("provider", "delete", "a provider with no models", {}, "spare")
    run_case("provider", "delete", "an unknown id", {}, "missing")

    # -- models: create ---------------------------------------------------
    run_case(
        "model", "create", "name and provider only", {"name": "m", "provider_id": "<seed>"}, "create"
    )
    run_case(
        "model",
        "create",
        "every field",
        {
            "name": "完整模型",
            "provider_id": "<seed>",
            "supports_tool_calls": False,
            "supports_image_input": True,
            "thinking_mode": True,
            "max_input_tokens": 32768,
            "max_output_tokens": 4096,
        },
        "create",
    )
    run_case("model", "create", "provider does not exist", {"name": "m", "provider_id": "nope"}, "create")
    run_case("model", "create", "empty name", {"name": "", "provider_id": "<seed>"}, "create")
    run_case("model", "create", "name at the 200 ceiling", {"name": "名" * 200, "provider_id": "<seed>"}, "create")
    run_case(
        "model", "create", "name one past the ceiling", {"name": "名" * 201, "provider_id": "<seed>"}, "create"
    )
    run_case("model", "create", "empty provider id", {"name": "m", "provider_id": ""}, "create")
    run_case(
        "model", "create", "negative token limit",
        {"name": "m", "provider_id": "<seed>", "max_input_tokens": -1}, "create",
    )
    run_case(
        "model", "create", "tool calls as a numeric string",
        {"name": "m", "provider_id": "<seed>", "supports_tool_calls": "yes"}, "create",
    )

    # -- models: update ---------------------------------------------------
    run_case("model", "update", "empty body changes nothing", {}, "model")
    run_case("model", "update", "name only", {"name": "改过的模型"}, "model")
    run_case("model", "update", "provider moved", {"provider_id": "<other>"}, "model")
    run_case("model", "update", "provider null keeps the row", {"provider_id": None}, "model")
    run_case("model", "update", "flags flipped", {"supports_tool_calls": False, "supports_image_input": True}, "model")
    run_case("model", "update", "token limits replaced", {"max_input_tokens": 1, "max_output_tokens": 2}, "model")
    run_case("model", "update", "provider does not exist", {"provider_id": "nope"}, "model")
    run_case(
        "model", "update", "unknown model and unknown provider is a 400",
        {"provider_id": "nope"}, "missing",
    )
    run_case("model", "update", "unknown id", {"name": "x"}, "missing")
    run_case("model", "update", "empty name", {"name": ""}, "model")

    # -- models: delete ---------------------------------------------------
    run_case("model", "delete", "a seeded model", {}, "model")
    run_case("model", "delete", "an unknown id", {}, "missing")

    OUT.write_text(
        json.dumps(
            {
                "provider_fields": PROVIDER_FIELDS,
                "model_fields": MODEL_FIELDS,
                "provider_omits": PROVIDER_OMITS,
                "seed_providers": SEED_PROVIDERS,
                "cases": cases,
            },
            ensure_ascii=False,
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    print(f"wrote {OUT} with {len(cases)} cases")


if __name__ == "__main__":
    generate()
