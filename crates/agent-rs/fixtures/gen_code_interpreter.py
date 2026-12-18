"""Capture ``code_interpreter`` calls from the real Python implementation.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_code_interpreter.py

Every response, model-facing text and exception message comes from the real
`agent.tools.code_interpreter.tool.code_interpreter` and
`agent.tools.registry.ToolRegistry`. Tracebacks are normalised to the user's
``<string>`` frames: the wrapper frame names this machine's ``tool.py`` path,
which a child interpreter cannot reproduce (ADR-243).
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path
from typing import Any, Dict, List

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.code_interpreter.tool import code_interpreter  # noqa: E402
from agent.tools.registry import ToolRegistry  # noqa: E402


def normalize_traceback(text: str) -> str:
    """Keep only frames from ``<string>`` plus the exception lines.

    The source traceback carries the ``tool.py`` wrapper frame (with its source
    line and carets); the Rust child harness has its own wrapper frame. Both
    are dropped, so the comparison is over the user-code frames and the final
    exception line.
    """
    out: List[str] = []
    keep = False
    for line in text.splitlines(keepends=True):
        if line.startswith('  File "'):
            keep = line.startswith('  File "<string>"')
            if keep:
                out.append(line)
            continue
        if keep or (line and not line[0].isspace() and not line.startswith("Traceback ")):
            out.append(line)
    return "".join(out)


def normalize_response(response: Any) -> Any:
    if isinstance(response, dict) and isinstance(response.get("traceback"), str):
        response = dict(response)
        response["traceback"] = normalize_traceback(response["traceback"])
    return response


def case(name: str, arguments: Dict[str, Any]) -> Dict[str, Any]:
    response = normalize_response(code_interpreter(**arguments))
    return {
        "name": name,
        "arguments": arguments,
        "response": response,
        "model_text": json.dumps(response),
    }


def cases() -> List[Dict[str, Any]]:
    preloaded = (
        "result = {\n"
        "    'math': math.sqrt(16),\n"
        "    'rand': random.Random(1).randint(0, 9),\n"
        "    'year': datetime(2020, 1, 2).year,\n"
        "    'json': json.loads('{\"k\": [1, 2]}'),\n"
        "    're': re.findall('a+', 'baaab'),\n"
        "    'py3': sys.version_info[0] == 3,\n"
        "}\n"
    )
    return [
        case("result_arithmetic", {"code": "result = 2 + 2"}),
        case("print_and_float", {"code": "print('hi')\nresult = 3.5"}),
        case("fallback_A", {"code": "A = [1, 2, 3]"}),
        case("fallback_order_total", {"code": "total = 10\nsum = 20"}),
        case("fallback_sum", {"code": "sum = 3\noutput = 4"}),
        case("fallback_answer", {"code": "answer = 'yes'"}),
        case("fallback_final", {"code": "final = True"}),
        case("fallback_value", {"code": "value = {'k': 'v'}"}),
        case("none_result_uses_fallback", {"code": "result = None\nanswer = 42"}),
        case("explicit_none_A_stops_fallback", {"code": "A = None\ntotal = 5"}),
        case(
            "stdout_and_stderr",
            {"code": "import sys\nprint('out')\nprint('err', file=sys.stderr)\nresult = 1"},
        ),
        case("preloaded_modules", {"code": preloaded}),
        case("unicode_result", {"code": "result = 'héllo 你好 😀'"}),
        case("nested_tuple_dict", {"code": "result = (1, {'b': 2, 'a': [3.0, None]})"}),
        case("dict_non_string_keys", {"code": "result = {1: 'a', 2.5: 'b'}"}),
        case("big_int", {"code": "result = 10 ** 30"}),
        case("float_exponent", {"code": "result = 1e20"}),
        case("fence_python", {"code": "```python\nresult = 7\n```"}),
        case("fence_py", {"code": "```py\nresult = 8\n```"}),
        case("fence_bare", {"code": "```\nresult = 9\n```"}),
        case("fence_leading_only", {"code": "```python\nresult = 10"}),
        case(
            "fence_with_surrounding_spaces",
            {"code": "  \n```python\nprint('spaced')\nA = 5\n```\n  "},
        ),
        case("crlf_code", {"code": "result = 1\r\nprint('x')\r\n"}),
        case("syntax_error_unclosed", {"code": "x = ("}),
        case("syntax_error_later_line", {"code": "a = 1\nb = 2\nc = ("}),
        case("value_error", {"code": "raise ValueError('boom')"}),
        case("zero_division", {"code": "1 / 0"}),
        case("name_error", {"code": "result = not_defined_anywhere"}),
        case(
            "nested_function_exception",
            {"code": "def f():\n    raise ValueError('boom')\nf()"},
        ),
        case(
            "chained_exception",
            {
                "code": (
                    "try:\n"
                    "    1 / 0\n"
                    "except Exception as inner:\n"
                    "    raise ValueError('outer') from inner\n"
                )
            },
        ),
        case(
            "custom_exception_class",
            {
                "code": (
                    "class CustomError(Exception):\n"
                    "    pass\n"
                    "raise CustomError('custom')\n"
                )
            },
        ),
        case("non_string_code_none", {"code": None}),
        case("non_string_code_int", {"code": 7}),
        case("non_string_code_bool", {"code": True}),
        case("non_string_code_list", {"code": [1, 2]}),
    ]


def registry_error(name: str, arguments: Dict[str, Any]) -> Dict[str, Any]:
    registry = ToolRegistry(enabled_tools=["code_interpreter"])
    try:
        registry.execute_tool("code_interpreter", arguments)
    except Exception as exc:  # noqa: BLE001 - the failure is the fixture
        return {"name": name, "arguments": arguments, "error": str(exc)}
    raise AssertionError(f"{name} did not raise")


def argument_errors() -> List[Dict[str, Any]]:
    return [
        registry_error("missing_code", {}),
        registry_error("unexpected_only", {"extra": 1}),
        registry_error("unexpected_with_code", {"code": "result = 1", "extra": True}),
        registry_error(
            "first_unexpected_wins",
            {"zzz": 1, "code": "result = 1", "aaa": 2},
        ),
    ]


def serialize_errors() -> List[Dict[str, Any]]:
    return [
        registry_error("set_result", {"code": "result = {1, 2}"}),
        registry_error("object_result", {"code": "result = object()"}),
    ]


def main() -> None:
    data = {
        "_source": "agent/tools/code_interpreter/tool.py, agent/tools/registry.py",
        "cases": cases(),
        "argument_errors": argument_errors(),
        "serialize_errors": serialize_errors(),
    }
    output = HERE / "code_interpreter.json"
    output.write_text(
        json.dumps(data, ensure_ascii=False, indent=1) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"wrote {output.name} {output.stat().st_size} bytes")


if __name__ == "__main__":
    main()
