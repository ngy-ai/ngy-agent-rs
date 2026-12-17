"""Capture `ask_user_question` validation, tool output and broker behavior.

Run with the source interpreter::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_questions.py

The fixture drives the real functions in `agent/tools/user_question.py` and
`agent/tools/ask_user_question/`: normalization and answer validation, the
tool's model-facing text/details, and the broker's event sequence for answered,
skipped and stopped questions. Ids and wall-clock stamps are normalized because
both sides generate fresh ones.
"""

from __future__ import annotations

import json
import os
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.models import ToolOutcome  # noqa: E402
from agent.tools.ask_user_question import (  # noqa: E402
    make_ask_user_question_tool,
)
from agent.tools.ask_user_question.questions import normalize_questions  # noqa: E402
from agent.tools.user_question import (  # noqa: E402
    QuestionResult,
    STATUS_ANSWERED,
    STATUS_NO_CLIENT,
    STATUS_STOPPED,
    UserQuestionBroker,
    UserQuestionRequest,
    validate_answers,
)

QUESTIONS = [
    {
        "id": "approach",
        "header": "Approach",
        "question": "Which way should I take?",
        "options": [
            {"label": "Rewrite (Recommended)", "description": "Start over."},
            {"label": "Patch it"},
        ],
    },
    {
        "id": "scope",
        "header": "  ",
        "question": "  How wide should the change be?  ",
        "options": [{"label": " Minimal ", "description": "  one file "}],
    },
]


def normalize(value):
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if key == "request_id":
                out[key] = "<id>"
            elif key == "created_at":
                out[key] = "<now>"
            else:
                out[key] = normalize(item)
        return out
    if isinstance(value, list):
        return [normalize(item) for item in value]
    return value


def normalize_cases():
    cases = [
        {"label": "valid_two_questions", "raw": QUESTIONS},
        {
            "label": "header_falls_back_to_prompt",
            "raw": [
                {
                    "id": "long",
                    "header": "",
                    "question": "Q" * 50,
                    "options": [{"label": "Yes"}],
                }
            ],
        },
        {
            "label": "stringified_values",
            "raw": [
                {
                    "id": 123,
                    "header": 7,
                    "question": True,
                    "options": [{"label": 9, "description": 0}],
                }
            ],
        },
        {"label": "empty_list", "raw": []},
        {"label": "not_a_list", "raw": {"questions": []}},
        {"label": "item_not_object", "raw": ["x"]},
        {"label": "missing_id", "raw": [{"question": "q", "options": [{"label": "a"}]}]},
        {"label": "duplicate_id", "raw": [QUESTIONS[0], QUESTIONS[0]]},
        {
            "label": "missing_question",
            "raw": [{"id": "q", "options": [{"label": "a"}]}],
        },
        {"label": "missing_options", "raw": [{"id": "q", "question": "q"}]},
        {"label": "empty_options", "raw": [{"id": "q", "question": "q", "options": []}]},
        {
            "label": "option_not_object",
            "raw": [{"id": "q", "question": "q", "options": ["a"]}],
        },
        {
            "label": "empty_label",
            "raw": [{"id": "q", "question": "q", "options": [{"label": "  "}]}],
        },
    ]
    out = []
    for case in cases:
        questions, error = normalize_questions(case["raw"])
        out.append(
            {
                "label": case["label"],
                "raw": case["raw"],
                "questions": questions,
                "error": error,
            }
        )
    return out


def tool_cases():
    def answered(_questions):
        return QuestionResult(
            answers={"approach": {"answers": ["Patch it", "only the parser"]}},
            status=STATUS_ANSWERED,
        )

    def stopped(_questions):
        return QuestionResult(answers={}, status=STATUS_STOPPED)

    def no_client(_questions):
        return QuestionResult(answers={}, status=STATUS_NO_CLIENT)

    cases = [
        ("no_client", QUESTIONS, no_client),
        ("answered", QUESTIONS, answered),
        ("stopped", QUESTIONS, stopped),
        ("invalid_questions", [{"id": "q"}], answered),
    ]
    out = []
    for label, questions, channel in cases:
        tool = make_ask_user_question_tool(channel)
        outcome = tool(questions=questions)
        assert isinstance(outcome, ToolOutcome)
        out.append(
            {
                "label": label,
                "questions": questions,
                "model_text": outcome.model_text,
                "details": outcome.details,
                "event_category": outcome.event_category,
            }
        )
    return out


def validate_cases():
    questions, _ = normalize_questions(QUESTIONS)
    request = UserQuestionRequest(
        request_id="req-1", task_id="task-1", questions=tuple(questions)
    )
    payloads = [
        {"answers": {"approach": {"answers": ["Patch it", "only the parser"]}}},
        {},
        {"answers": {"approach": {}}},
        {"answers": {"approach": {"answers": []}}},
        {"answers": {"nope": {"answers": ["x"]}}},
        {"answers": {"approach": "x"}},
        {"answers": {"approach": {"answers": "x"}}},
        {"answers": {"approach": {"answers": [1]}}},
        {"answers": []},
        [],
    ]
    out = []
    for payload in payloads:
        answers, error = validate_answers(request, payload)
        out.append({"payload": payload, "answers": answers, "error": error})
    return out


def broker_cases():
    out = []
    for label, action, questions in [
        (
            "answered",
            "answered",
            normalize_questions(QUESTIONS)[0],
        ),
        (
            "skipped",
            "skipped",
            normalize_questions(QUESTIONS)[0],
        ),
        (
            "stopped",
            "stopped",
            normalize_questions(QUESTIONS[:1])[0],
        ),
    ]:
        events = []
        stop = {"value": False}

        def emit(category, title, data):
            events.append(
                {"category": category, "title": title, "data": normalize(data)}
            )

        broker = UserQuestionBroker(
            task_id="task-1", emit=emit, should_stop=lambda: stop["value"]
        )
        box = {}

        def worker():
            box["result"] = broker.ask(questions)

        thread = threading.Thread(target=worker)
        thread.start()
        deadline = time.monotonic() + 5.0
        pending = None
        while time.monotonic() < deadline:
            pending = broker.pending()
            if pending is not None:
                break
            time.sleep(0.01)
        assert pending is not None, f"{label}: no pending request"
        request = normalize(pending.to_payload())
        if action == "answered":
            broker.resolve(
                pending.request_id,
                {"approach": {"answers": ["Patch it", "only the parser"]}},
            )
        elif action == "skipped":
            broker.resolve(pending.request_id, {})
        else:
            stop["value"] = True
        thread.join(timeout=5.0)
        assert not thread.is_alive(), f"{label}: broker did not finish"
        result = box["result"]
        out.append(
            {
                "label": label,
                "questions": questions,
                "request": request,
                "events": events,
                "result": {
                    "answers": result.answers,
                    "status": result.status,
                    "note": result.note(),
                    "response": result.response(),
                },
            }
        )
    return out


def main() -> None:
    fixture = {
        "normalize_cases": normalize_cases(),
        "validate_cases": validate_cases(),
        "tool_cases": tool_cases(),
        "broker_cases": broker_cases(),
    }
    text = json.dumps(fixture, ensure_ascii=False, indent=1, default=str)
    (HERE / "questions.json").write_text(text, encoding="utf-8")
    print("wrote questions.json", len(text))


if __name__ == "__main__":
    main()
