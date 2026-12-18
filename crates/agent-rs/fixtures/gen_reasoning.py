"""Capture reasoning-translation rules and passes from the real Python source.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_reasoning.py

Expected values come from calling `agent.runtime.reasoning_translate` itself:
`LOCALE_LANGUAGES`, `is_supported_locale`, `split_reasoning`,
`reasoning_traces` and `translate_missing_reasoning`. The model endpoint is a
scripted provider injected where `build_provider` would construct an adapter, the
RPM budget is an explicit `available_requests` result, and the monitor store is an
in-memory stand-in holding real `dao.llm` entity rows and `dao.translations`
entities - no SQLite database in the Python repo is touched.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
from types import SimpleNamespace

REPO_ROOT = Path(__file__).resolve().parents[4]
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from commons import state as global_state
from dao.llm import ModelEntity, ProviderEntity
from dao.translations import TranslationCreate, TranslationEntity

import agent.runtime.reasoning_translate as rt

NOW = "2026-12-18T03:00:00+00:00"


def provider_row(
    provider_id: str = "provider-1",
    protocol: str = "openai",
    base_url: str = "http://127.0.0.1:18080/v1",
    api_key: str = "sk-test",
) -> ProviderEntity:
    return ProviderEntity(
        provider_id=provider_id,
        name="Test Provider",
        protocol=protocol,
        base_url=base_url,
        api_key=api_key,
        rpm_limit=0,
        model_count=1,
        created_at=NOW,
        updated_at=NOW,
    )


def model_row(
    model_id: str = "model-1",
    name: str = "translator",
    provider_id: str = "provider-1",
    protocol: str = "openai",
    base_url: str = "http://127.0.0.1:18080/v1",
) -> ModelEntity:
    return ModelEntity(
        model_id=model_id,
        name=name,
        provider_id=provider_id,
        provider_name="Test Provider",
        protocol=protocol,
        base_url=base_url,
        supports_tool_calls=True,
        supports_image_input=False,
        thinking_mode=False,
        max_input_tokens=0,
        max_output_tokens=0,
        created_at=NOW,
        updated_at=NOW,
    )


class FakeLlm:
    def __init__(self, models: list[ModelEntity], providers: list[ProviderEntity]):
        self.models = {row.model_id: row for row in models}
        self.providers = {row.provider_id: row for row in providers}

    def get_model(self, model_id: str):
        return self.models.get(model_id)

    def get_provider(self, provider_id: str):
        return self.providers.get(provider_id)


class FakeStore:
    def __init__(
        self,
        events: list[SimpleNamespace],
        models: list[ModelEntity],
        providers: list[ProviderEntity],
        stored: list[dict],
    ):
        self.events = events
        self.llm = FakeLlm(models, providers)
        self.translations: dict[tuple[str, str], TranslationEntity] = {}
        self.saved: list[dict] = []
        for item in stored:
            key = (item["event_id"], item["locale"])
            self.translations[key] = TranslationEntity(
                event_id=item["event_id"],
                locale=item["locale"],
                text=item["text"],
                model_id=item.get("model_id", ""),
                created_at=NOW,
            )

    def get_events(self, task_id: str):
        return [event for event in self.events if event.task_id == task_id]

    def list_reasoning_translations(self, task_id: str, locale: str):
        ids = {event.event_id for event in self.events if event.task_id == task_id}
        return [
            item
            for (event_id, item_locale), item in self.translations.items()
            if event_id in ids and item_locale == locale
        ]

    def save_reasoning_translation(self, payload: TranslationCreate):
        self.saved.append(payload.model_dump())
        entity = TranslationEntity(
            event_id=payload.event_id,
            locale=payload.locale,
            text=payload.text,
            model_id=payload.model_id,
            created_at=NOW,
        )
        self.translations[(payload.event_id, payload.locale)] = entity
        return entity


class FakeProviderError(RuntimeError):
    pass


class ScriptedProvider:
    def __init__(self, responses: list[dict], calls: list[dict]):
        self.responses = list(responses)
        self.calls = calls

    def chat_completion(self, messages):
        system = messages[0]["content"] if messages else ""
        user = messages[1]["content"] if len(messages) > 1 else ""
        self.calls.append({"system": system, "user": user})
        if not self.responses:
            raise FakeProviderError("no scripted response left")
        response = self.responses.pop(0)
        if "error" in response:
            name = response["error"]
            message = response.get("message", "")
            if name == "RpmLimitError":
                exc = rt.RpmLimitError("openai", "http://127.0.0.1:18080/v1", 1, 120.0, 60.0)
                response["message"] = str(exc)
                raise exc
            raise FakeProviderError(message)
        content = response.get("content")
        message = SimpleNamespace(content=content)
        return SimpleNamespace(choices=[SimpleNamespace(message=message)])


def event(task_id: str, event_id: str, category: str, data: dict) -> SimpleNamespace:
    return SimpleNamespace(task_id=task_id, event_id=event_id, category=category, data=data)


def locale_cases() -> dict:
    return {
        "entries": [{"locale": code, "language": name} for code, name in rt.LOCALE_LANGUAGES.items()],
        "supported": [
            {"locale": locale, "expected": rt.is_supported_locale(locale)}
            for locale in [*rt.LOCALE_LANGUAGES, "", "ja", "zh-cn", "zh-CN "]
        ],
    }


def split_cases() -> list[dict]:
    inputs = [
        ("empty", "", 3000),
        ("one_paragraph", "hello world", 3000),
        ("two_short_paragraphs", "aaa\n\nbbb", 3000),
        ("split_paragraphs", "aaa\n\nbbb\n\nccc", 6),
        ("exact_boundary", "abcdef\n\ngh", 8),
        ("long_paragraph", "x" * 10, 4),
        ("unicode_cut", "你好世界", 3),
        ("zero_limit_means_one", "abc", 0),
        ("keeps_blank_paragraphs", "a\n\n\n\nb", 4),
        ("single_newline_is_not_a_split", "a\nb\nc", 10),
    ]
    return [
        {
            "name": name,
            "text": text,
            "max_chars": max_chars,
            "expected": rt.split_reasoning(text, max_chars),
        }
        for name, text, max_chars in inputs
    ]


def trace_cases() -> list[dict]:
    cases = []
    events = [
        event("task-1", "e-request", "llm_request", {"reasoning": "ignored request"}),
        event("task-1", "e-null", "llm_response", {"reasoning": None}),
        event("task-1", "e-missing", "llm_response", {"content": "answer"}),
        event("task-1", "e-empty", "llm_response", {"reasoning": ""}),
        event("task-1", "e-spaces", "llm_response", {"reasoning": "  \n\t "}),
        event("task-1", "e-string", "llm_response", {"reasoning": "  think first  "}),
        event("task-1", "e-blocks", "llm_response", {"reasoning": [{"type": "thinking", "thinking": "hmm"}]}),
        event("task-1", "e-content-only", "llm_response", {"reasoning_content": "not read"}),
        event("task-2", "e-other-task", "llm_response", {"reasoning": "other task"}),
    ]
    store = FakeStore(events, [], [], [])
    global_state.monitor_store = store
    cases.append(
        {
            "name": "filters_and_collapses",
            "task_id": "task-1",
            "events": [
                {
                    "event_id": item.event_id,
                    "task_id": item.task_id,
                    "category": item.category,
                    "data": item.data,
                }
                for item in events
            ],
            "expected": [[event_id, text] for event_id, text in rt.reasoning_traces("task-1")],
        }
    )
    return cases


def translation_cases() -> list[dict]:
    cases: list[dict] = []

    def add(
        name: str,
        *,
        model_id: str = "model-1",
        models: list[ModelEntity] | None = None,
        providers: list[ProviderEntity] | None = None,
        events: list[SimpleNamespace] | None = None,
        stored: list[dict] | None = None,
        responses: list[dict] | None = None,
        locale: str = "zh-CN",
        force: bool = False,
        budget: int | None = None,
        task_id: str = "task-1",
    ):
        models = [model_row()] if models is None else models
        providers = [provider_row()] if providers is None else providers
        events = [] if events is None else events
        stored = [] if stored is None else stored
        responses = [] if responses is None else responses
        store = FakeStore(events, models, providers, stored)
        calls: list[dict] = []
        built: list[dict] = []

        def make_provider(protocol: str, config):
            built.append(
                {
                    "protocol": protocol,
                    "base_url": getattr(config, "base_url", None),
                    "model": getattr(config, "model", ""),
                    "api_key": getattr(config, "api_key", ""),
                }
            )
            return ScriptedProvider(responses, calls)

        class FakeThrottle:
            def available_requests(self, protocol: str, base_url: str):
                return budget

        global_state.monitor_store = store
        global_state.translation_model_id = model_id
        original_build = rt.build_provider
        original_throttle = rt.provider_throttle
        rt.build_provider = make_provider
        rt.provider_throttle = FakeThrottle()
        try:
            try:
                result = rt.translate_missing_reasoning(task_id, locale, force=force)
                expected = {
                    "locale": result["locale"],
                    "model_id": result["model_id"],
                    "items": result["items"],
                    "translated": result["translated"],
                    "skipped": result["skipped"],
                    "failed": result["failed"],
                    "deferred": result["deferred"],
                    "errors": result["errors"],
                }
            except Exception as exc:  # noqa: BLE001
                expected = {"error": f"{exc.__class__.__name__}: {exc}"}
        finally:
            rt.build_provider = original_build
            rt.provider_throttle = original_throttle

        cases.append(
            {
                "name": name,
                "task_id": task_id,
                "locale": locale,
                "force": force,
                "translation_model_id": model_id,
                "budget": budget,
                "models": [row.model_dump(mode="json") for row in models],
                "providers": [row.model_dump(mode="json") for row in providers],
                "events": [
                    {
                        "task_id": item.task_id,
                        "event_id": item.event_id,
                        "category": item.category,
                        "data": item.data,
                    }
                    for item in events
                ],
                "stored": stored,
                "responses": responses,
                "expected": expected,
                "calls": calls,
                "built": built,
            }
        )

    response_events = [
        event("task-1", "e1", "llm_response", {"reasoning": "first thought"}),
        event("task-1", "e2", "llm_response", {"reasoning": "second thought"}),
    ]

    add("not_configured", model_id="", events=response_events)
    add(
        "deleted_model",
        model_id="missing-model",
        events=response_events,
    )
    add("unsupported_locale", locale="ja", events=response_events)
    add(
        "no_traces",
        events=[event("task-1", "r1", "llm_request", {"reasoning": "request only"})],
    )
    add(
        "translates_and_skips",
        events=response_events,
        stored=[
            {
                "event_id": "e1",
                "locale": "zh-CN",
                "text": "已存译文",
                "model_id": "model-old",
            }
        ],
        responses=[{"content": " 第二段思考 "}],
    )
    add(
        "force_retranslates",
        events=response_events,
        force=True,
        stored=[
            {
                "event_id": "e1",
                "locale": "zh-CN",
                "text": "已存译文",
                "model_id": "model-old",
            }
        ],
        responses=[{"content": "新一"}, {"content": "新二"}],
    )
    long_trace = "a" * 2000 + "\n\n" + "b" * 2000 + "\n\n" + "c" * 2000
    add(
        "chunks_and_join",
        events=[event("task-1", "e-long", "llm_response", {"reasoning": long_trace})],
        responses=[{"content": "A"}, {"content": " B "}, {"content": ""}],
    )
    add(
        "failure_continues",
        events=response_events,
        responses=[
            {"error": "FakeProviderError", "message": "boom"},
            {"content": "ok"},
        ],
    )
    add(
        "empty_translation",
        events=[response_events[0]],
        responses=[{"content": "   "}],
    )
    add("budget_zero", events=response_events, budget=0)
    add(
        "budget_partial",
        events=[
            event("task-1", "e-long", "llm_response", {"reasoning": long_trace}),
            event("task-1", "e-next", "llm_response", {"reasoning": "later thought"}),
        ],
        responses=[{"content": "A"}, {"content": "B"}, {"content": "C"}],
        budget=1,
    )
    add(
        "rpm_limit_defers",
        events=response_events,
        responses=[{"error": "RpmLimitError"}],
        budget=None,
    )
    add(
        "blocks_repr",
        events=[
            event(
                "task-1",
                "e-blocks",
                "llm_response",
                {"reasoning": [{"type": "thinking", "thinking": "hmm"}]},
            )
        ],
        responses=[{"content": "translated"}],
    )
    add(
        "anthropic_provider",
        models=[
            model_row(
                model_id="model-2",
                provider_id="provider-2",
                protocol="anthropic",
                base_url="",
            )
        ],
        providers=[
            provider_row(
                provider_id="provider-2",
                protocol="anthropic",
                base_url="",
                api_key="",
            )
        ],
        model_id="model-2",
        events=[event("task-1", "e1", "llm_response", {"reasoning": "one"})],
        responses=[{"content": "translated"}],
    )
    add(
        "missing_provider_falls_back",
        models=[
            model_row(
                model_id="model-2",
                protocol="",
                base_url="",
                provider_id="provider-x",
            )
        ],
        providers=[],
        model_id="model-2",
        events=[event("task-1", "e1", "llm_response", {"reasoning": "one"})],
        responses=[{"content": "translated"}],
    )
    return cases


def main() -> None:
    data = {
        "_source": "agent/runtime/reasoning_translate.py",
        "locales": locale_cases(),
        "split": split_cases(),
        "traces": trace_cases(),
        "cases": translation_cases(),
    }
    output = Path(__file__).with_name("reasoning.json")
    output.write_text(
        json.dumps(data, ensure_ascii=False, indent=1) + "\n", encoding="utf-8", newline="\n"
    )
    print(f"wrote {output.name} {output.stat().st_size} bytes")


if __name__ == "__main__":
    main()
