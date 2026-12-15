"""Record the source tool-test route's packaging rules into `tool_test.json`.

Run from the Python repository root:

    ./.venv/Scripts/python.exe ../ngy-rust-agent/crates/agent-rs/fixtures/gen_tool_test.py

`_clip`, `_split_outcome` and `_run_tool` are imported from `routes/tool_api.py`
itself, so the fixture is the real route's behavior on synthetic outcomes rather
than a re-reading of the code. `duration_ms` and the echoed tool name are left
out of each expectation because the port's timing/naming are not what is compared.
"""

from __future__ import annotations

import json
from pathlib import Path

from agent.models import ToolOutcome
from routes.tool_api import MAX_RESULT_CHARS, _clip, _run_tool, _split_outcome

HERE = Path(__file__).resolve().parent


class ToolError(Exception):
    """The Python route prints the exception class; the Rust executor's one class
    is `ToolError`, so recording this name makes the expected prefix comparable."""


class FakeRegistry:
    def __init__(self, action):
        self.action = action

    def execute_tool(self, tool_name, arguments):
        if isinstance(self.action, BaseException):
            raise self.action
        return self.action


def response_fields(response) -> dict:
    data = response.model_dump() if hasattr(response, "model_dump") else response.dict()
    return {
        "ok": data["ok"],
        "result": data["result"],
        "details": data["details"],
        "error": data["error"],
        "truncated": data["truncated"],
    }


def run_case(label: str, action) -> dict:
    response = _run_tool(FakeRegistry(action), "fixture_tool", {})
    return {"label": label, "expected": response_fields(response)}


clip_texts = [
    "",
    "hello",
    "中文🙂abc",
    "x" * MAX_RESULT_CHARS,
    "x" * (MAX_RESULT_CHARS + 1),
    "中文" * (MAX_RESULT_CHARS // 2 + 1),
    "a" * (MAX_RESULT_CHARS - 2) + "尾部",
    "a" * (MAX_RESULT_CHARS + 5) + "尾巴",
]
clip_cases = []
for text in clip_texts:
    clipped, truncated = _clip(text)
    clip_cases.append({
        "text": text,
        "clipped": clipped,
        "truncated": truncated,
    })

# Keys are inserted in the order serde_json's default map prints them too
# (`nested` before `中文`, `items` before `ok`), so pretty-print comparison is
# about formatting rather than object-key ordering.
outcome = ToolOutcome(
    model_text="first\nsecond",
    event_category={},
    event_title="t",
    details={"nested": {"items": [1, 2], "ok": True}, "中文": "值"},
)
outcome_result, outcome_details = _split_outcome(outcome)
plain_result, plain_details = _split_outcome("plain text")

run_cases = [
    run_case("plain outcome", ToolOutcome(model_text="done", details={})),
    run_case("unicode details pretty printed", outcome),
    run_case("quiet success", ToolOutcome(model_text="", details={})),
    run_case(
        "result clipped at cap",
        ToolOutcome(model_text="x" * (MAX_RESULT_CHARS + 7), details={}),
    ),
    run_case(
        "details clipped at cap",
        ToolOutcome(model_text="ok", details={"data": "y" * (MAX_RESULT_CHARS + 3)}),
    ),
    run_case("exception becomes failure", ToolError("kaput")),
    run_case(
        "long exception clipped",
        ToolError("v" * (MAX_RESULT_CHARS + 4)),
    ),
]

output = {
    "_source": (
        "routes/tool_api.py's _clip, _split_outcome and _run_tool over synthetic "
        "tool outcomes; duration_ms and tool are omitted from expectations"
    ),
    "max_result_chars": MAX_RESULT_CHARS,
    "clip_cases": clip_cases,
    "split_cases": [
        {
            "label": "outcome with details",
            "result": outcome_result,
            "details": outcome_details,
        },
        {
            "label": "plain string outcome",
            "result": plain_result,
            "details": plain_details,
        },
    ],
    "run_cases": run_cases,
}

(HERE / "tool_test.json").write_text(json.dumps(output, ensure_ascii=False, indent=1), encoding="utf-8")
print(f"wrote tool_test.json: {len(clip_cases)} clip, {len(run_cases)} run cases")
