"""Capture the RPM limiter policy and throttle-wait reporting from the source.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_provider_rate.py

`ProviderThrottle` is driven with an injected fake clock and sleep, so the case
transcripts pin the policy ("the third request waits a window") without waiting a
minute. The wait-report cases call `_report_throttle_wait` with the limiter's
per-thread readings patched, exactly as the source's own tests do.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.agent_loop import model_turn  # noqa: E402
from agent.agent_loop.model_turn import _report_throttle_wait  # noqa: E402
from agent.provider import canonicalize_provider  # noqa: E402
from agent.rate_limit import ProviderThrottle, RpmLimitError, bucket_key  # noqa: E402


class _FakeClock:
    def __init__(self):
        self.now = 0.0
        self.sleeps = []

    def monotonic(self):
        return self.now

    def sleep(self, seconds):
        self.sleeps.append(seconds)
        self.now += seconds

    def advance(self, seconds):
        self.now += seconds


def rate_limit_cases():
    local = "http://127.0.0.1:11434/v1"
    gateway = "https://gateway.example.com/v1"
    cases = [
        (
            "unconfigured_never_waits",
            {},
            60.0,
            [
                ("acquire", "openai", local),
                ("acquire", "openai", local),
                ("acquire", "openai", local),
                ("available", "openai", local),
                ("limit_for", "openai", local),
                ("take_last_wait",),
            ],
        ),
        (
            "limit_two_waits_for_the_window",
            {bucket_key("openai", local): 2},
            60.0,
            [
                ("acquire", "openai", local),
                ("acquire", "openai", local),
                ("acquire", "openai", local),
                ("acquire", "openai", local),
                ("available", "openai", local),
                ("take_last_wait",),
                ("take_last_wait",),
            ],
        ),
        (
            "window_passes",
            {bucket_key("openai", local): 1},
            60.0,
            [
                ("acquire", "openai", local),
                ("available", "openai", local),
                ("advance", 61.0),
                ("available", "openai", local),
                ("acquire", "openai", local),
            ],
        ),
        (
            "wait_cap_error",
            {bucket_key("openai", local): 1},
            5.0,
            [
                ("acquire", "openai", local),
                ("acquire", "openai", local),
                ("available", "openai", local),
            ],
        ),
        (
            "two_base_urls_and_providers",
            {
                bucket_key("openai", local): 1,
                bucket_key("openai", gateway): 1,
                bucket_key("anthropic", local): 1,
            },
            5.0,
            [
                ("acquire", "openai", local),
                ("acquire", "openai", gateway),
                ("acquire", "anthropic", local),
                ("available", "openai", gateway),
            ],
        ),
        (
            "spellings_and_v1_suffix_share_one_bucket",
            {bucket_key("openai", local): 1},
            5.0,
            [
                ("acquire", "openai-compatible", local),
                ("acquire", "ollama", "http://127.0.0.1:11434"),
            ],
        ),
        (
            "configure_zero_lifts_the_limit",
            {bucket_key("openai", local): 1},
            5.0,
            [
                ("acquire", "openai", local),
                ("configure", {bucket_key("openai", local): 0}),
                ("acquire", "openai", local),
                ("limit_for", "openai", local),
            ],
        ),
        (
            "reconfigure_keeps_recorded_hits",
            {bucket_key("openai", local): 1},
            5.0,
            [
                ("acquire", "openai", local),
                ("configure", {bucket_key("openai", local): 1}),
                ("acquire", "openai", local),
            ],
        ),
        (
            "negative_limits_are_unlimited",
            {bucket_key("openai", local): -5},
            5.0,
            [
                ("acquire", "openai", local),
                ("limit_for", "openai", local),
            ],
        ),
        (
            "configure_endpoints_reads_records",
            {},
            5.0,
            [
                (
                    "configure_endpoints",
                    [
                        {"protocol": "openai", "base_url": local, "rpm_limit": 7},
                        {"protocol": "anthropic", "base_url": "", "rpm_limit": 0},
                    ],
                ),
                ("limit_for", "openai", local),
                ("limit_for", "anthropic", ""),
                ("available", "openai", local),
                ("available", "anthropic", ""),
            ],
        ),
    ]
    out = []
    for label, limits, cap, ops in cases:
        clock = _FakeClock()
        limiter = ProviderThrottle(
            clock=clock.monotonic, sleep=clock.sleep, wait_cap_seconds=cap
        )
        limiter.configure(limits)
        recorded = []
        for op in ops:
            name = op[0]
            if name == "acquire":
                try:
                    waited = limiter.acquire(op[1], op[2])
                    result = {"ok": True, "waited": round(waited, 6)}
                except RpmLimitError as exc:
                    result = {
                        "ok": False,
                        "message": str(exc),
                        "provider": exc.provider,
                        "base_url": exc.base_url,
                        "limit": exc.limit,
                        "wait_seconds": exc.wait_seconds,
                        "cap_seconds": exc.cap_seconds,
                    }
                recorded.append({"op": name, "provider": op[1], "base_url": op[2], "result": result})
            elif name == "advance":
                clock.advance(op[1])
                recorded.append({"op": name, "seconds": op[1]})
            elif name == "available":
                recorded.append(
                    {"op": name, "provider": op[1], "base_url": op[2], "result": limiter.available_requests(op[1], op[2])}
                )
            elif name == "limit_for":
                recorded.append(
                    {"op": name, "provider": op[1], "base_url": op[2], "result": limiter.limit_for(op[1], op[2])}
                )
            elif name == "take_last_wait":
                recorded.append({"op": name, "result": round(limiter.take_last_wait(), 6)})
            elif name == "configure":
                limiter.configure(op[1])
                recorded.append({"op": name, "value": op[1]})
            elif name == "configure_endpoints":
                limiter.configure_endpoints(op[1])
                recorded.append({"op": name, "value": op[1]})
        out.append(
            {
                "label": label,
                "limits": limits,
                "wait_cap": cap,
                "ops": recorded,
                "sleeps": [round(value, 6) for value in clock.sleeps],
            }
        )
    return out


def endpoint_cases():
    local = "http://127.0.0.1:11434"
    rows = []
    for protocol, base_url in (
        ("openai", local),
        ("openai", local + "/"),
        ("openai-compatible", local + "/v1"),
        ("anthropic_compatible", ""),
        ("anthropic", " https://api.anthropic.com "),
        ("gemini", "https://gemini.example/"),
    ):
        rows.append(
            {
                "protocol": protocol,
                "base_url": base_url,
                "canonical": canonicalize_provider(protocol),
                "bucket_key": bucket_key(protocol, base_url),
            }
        )
    return rows


def throttle_report_cases():
    cases = []
    for label, waited, limit, step in (
        ("a_wait_becomes_a_debug_event", 2.5, 6, 3),
        ("no_wait_reports_nothing", 0.0, 6, 2),
        ("sub_millisecond_rounds_to_zero", 0.0004, 1, 1),
        ("long_wait", 61.0, 2, 4),
    ):
        events = []
        attributes = {}

        class Span:
            def set_attribute(self, key, value):
                attributes[key] = value

        provider = SimpleNamespace(
            config=SimpleNamespace(
                provider_protocol="openai",
                model="fake-model",
                base_url="http://127.0.0.1:11434/v1",
            )
        )
        with (
            patch.object(model_turn.provider_throttle, "take_last_wait", return_value=waited),
            patch.object(model_turn.provider_throttle, "limit_for", return_value=limit),
        ):
            _report_throttle_wait(
                Span(), provider, step, lambda task_id, event: events.append(event), "task-1"
            )
        event = events[0] if events else None
        cases.append(
            {
                "label": label,
                "waited": waited,
                "limit": limit,
                "step": step,
                "provider_protocol": "openai",
                "model": "fake-model",
                "base_url": "http://127.0.0.1:11434/v1",
                "expected": {
                    "event": (
                        {"category": event.category.value, "title": event.title, "data": event.data}
                        if event
                        else None
                    ),
                    "attributes": attributes,
                },
            }
        )
    return cases


def main() -> None:
    payload = {
        "_source": "agent/rate_limit.py, agent/agent_loop/model_turn.py",
        "rate_limit": rate_limit_cases(),
        "endpoints": endpoint_cases(),
        "throttle_reports": throttle_report_cases(),
    }
    text = json.dumps(payload, ensure_ascii=False, indent=1)
    (HERE / "provider_rate.json").write_text(text, encoding="utf-8")
    print("wrote provider_rate.json", len(text), "bytes")


if __name__ == "__main__":
    main()
