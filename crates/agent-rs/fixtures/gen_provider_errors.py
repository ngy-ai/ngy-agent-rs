"""Capture provider construction and HTTP failure phrasing from the source.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_provider_errors.py

Each refusal is produced by the real constructor or adapter call; `requests.post`
is patched at the transport edge and the Anthropic SDK import is stubbed so the
missing-key branch is reachable without the package installed. The expected
message is `describe_llm_failure` on the exception the source raised.
"""

from __future__ import annotations

import json
import os
import sys
import types
from pathlib import Path
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.llm_errors import describe_llm_failure  # noqa: E402
from agent.provider import ProviderConfig  # noqa: E402
from agent.provider.anthropic_compatible import AnthropicOllamaProvider  # noqa: E402
from agent.provider.factory import build_provider  # noqa: E402
from agent.provider.gemini import GeminiProvider  # noqa: E402


def _config(protocol, *, model="model-x", api_key="key", base_url=None):
    return ProviderConfig(
        provider_protocol=protocol,
        model=model,
        api_key=api_key,
        base_url=base_url,
    )


def _stub_anthropic():
    module = types.ModuleType("anthropic")
    module.Anthropic = lambda api_key: None
    return module


class _FakeResponse:
    def __init__(self, status_code=200, text=""):
        self.status_code = status_code
        self.text = text

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False

    def iter_lines(self, decode_unicode=True):
        return iter(())

    def json(self):
        return {}


def error_cases():
    out = []

    def describe(exc, provider):
        failure = describe_llm_failure(exc, provider)
        return {"message": str(failure), "type": type(exc).__name__}

    with patch.dict(sys.modules, {"anthropic": _stub_anthropic()}):
        try:
            build_provider("anthropic", _config("anthropic", api_key=""))
            raise AssertionError("expected a missing-key refusal")
        except Exception as exc:  # noqa: BLE001
            out.append(
                {
                    "label": "anthropic_missing_key",
                    "config": {"provider_protocol": "anthropic", "model": "model-x", "api_key": "", "base_url": None},
                    "expected": {"message": str(exc), "type": type(exc).__name__},
                }
            )

    try:
        AnthropicOllamaProvider(_config("anthropic_compatible", base_url=None))
        raise AssertionError("expected a missing base_url refusal")
    except Exception as exc:  # noqa: BLE001
        out.append(
            {
                "label": "anthropic_compatible_missing_base_url",
                "config": {"provider_protocol": "anthropic_compatible", "model": "model-x", "api_key": "key", "base_url": None},
                "expected": {"message": str(exc), "type": type(exc).__name__},
            }
        )

    try:
        GeminiProvider(_config("gemini", api_key=""))
        raise AssertionError("expected a missing-key refusal")
    except Exception as exc:  # noqa: BLE001
        out.append(
            {
                "label": "gemini_missing_key",
                "config": {"provider_protocol": "gemini", "model": "model-x", "api_key": "", "base_url": None},
                "expected": {"message": str(exc), "type": type(exc).__name__},
            }
        )

    try:
        build_provider("azure", None)
        raise AssertionError("expected an unsupported-protocol refusal")
    except Exception as exc:  # noqa: BLE001
        out.append(
            {
                "label": "unsupported_protocol",
                "config": {"provider_protocol": "azure", "model": "model-x", "api_key": "", "base_url": None},
                "expected": {"message": str(exc), "type": type(exc).__name__},
            }
        )

    bedrock = build_provider(
        "bedrock",
        _config("bedrock", model="bedrock-model", api_key="", base_url=None),
    )
    try:
        bedrock.chat_completion(messages=[{"role": "user", "content": "hi"}])
        raise AssertionError("expected the Bedrock placeholder")
    except Exception as exc:  # noqa: BLE001
        out.append(
            {
                "label": "bedrock_placeholder",
                "config": {"provider_protocol": "bedrock", "model": "bedrock-model", "api_key": "", "base_url": None},
                "expected": describe(exc, bedrock),
            }
        )

    compatible = build_provider(
        "anthropic_compatible",
        _config("anthropic_compatible", model="m", api_key="key", base_url="http://localhost:11434"),
    )
    with patch("requests.post", return_value=_FakeResponse(400, "bad things")):
        try:
            compatible.chat_completion(
                messages=[{"role": "user", "content": "hi"}], tool_choice="auto"
            )
            raise AssertionError("expected a status error")
        except Exception as exc:  # noqa: BLE001
            out.append(
                {
                    "label": "anthropic_compatible_http_error",
                    "config": {"provider_protocol": "anthropic_compatible", "model": "m", "api_key": "key", "base_url": "http://localhost:11434"},
                    "status": 400,
                    "detail": "bad things",
                    "expected": describe(exc, compatible),
                }
            )

    with patch("requests.post", return_value=_FakeResponse(502, "upstream")):
        try:
            list(
                compatible.stream_chat_completion(
                    messages=[{"role": "user", "content": "hi"}], tool_choice="auto"
                )
            )
            raise AssertionError("expected a stream status error")
        except Exception as exc:  # noqa: BLE001
            out.append(
                {
                    "label": "anthropic_compatible_stream_error",
                    "config": {"provider_protocol": "anthropic_compatible", "model": "m", "api_key": "key", "base_url": "http://localhost:11434"},
                    "status": 502,
                    "detail": "upstream",
                    "expected": describe(exc, compatible),
                }
            )

    gemini = build_provider(
        "gemini",
        _config("gemini", model="gemini-x", api_key="k", base_url="http://gemini.example"),
    )
    with patch("requests.post", return_value=_FakeResponse(429, "slow down")):
        try:
            gemini.chat_completion(messages=[{"role": "user", "content": "hi"}])
            raise AssertionError("expected a Gemini status error")
        except Exception as exc:  # noqa: BLE001
            out.append(
                {
                    "label": "gemini_http_error",
                    "config": {"provider_protocol": "gemini", "model": "gemini-x", "api_key": "k", "base_url": "http://gemini.example"},
                    "status": 429,
                    "detail": "slow down",
                    "expected": describe(exc, gemini),
                }
            )
    return out


def main() -> None:
    payload = {
        "_source": "agent/provider/factory.py, agent/llm_errors.py",
        "errors": error_cases(),
    }
    text = json.dumps(payload, ensure_ascii=False, indent=1)
    (HERE / "provider_errors.json").write_text(text, encoding="utf-8")
    print("wrote provider_errors.json", len(text), "bytes")


if __name__ == "__main__":
    main()
