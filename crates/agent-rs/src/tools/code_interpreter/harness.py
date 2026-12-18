"""The child-interpreter harness behind the Rust ``code_interpreter`` tool.

Ported from ``agent/tools/code_interpreter/tool.py`` (ADR-243): fence stripping,
the preloaded namespace, stdout/stderr capture, the ``result`` fallback order
and the SyntaxError / Exception response shapes are the source's. The code
arrives as ``{"code": ...}`` on stdin; the file named by ``sys.argv[1]`` gets
``{"ok": true, "text": "<json.dumps(response)>"}`` (the model-facing text the
Python registry would build) or ``{"ok": false, "error": "..."}`` when the
response cannot be serialised.

Tracebacks keep only frames from the user's ``<string>`` code: the wrapper
frame from ``tool.py`` has no portable counterpart in this harness, and dropping
both wrapper frames is the one documented difference (ADR-243).
"""

import builtins
import contextlib
import io
import json
import math
import random
import re
import sys
import traceback
from datetime import datetime


def _main():
    out_path = sys.argv[1]
    payload = json.loads(sys.stdin.buffer.read().decode("utf-8"))
    code = payload.get("code")

    output_buffer = io.StringIO()
    error_buffer = io.StringIO()
    try:
        code = re.sub(r"^```(?:python|py)?\s*\n", "", code.strip())
        code = re.sub(r"\n```\s*$", "", code)
        code = re.sub(r"^```\s*", "", code)
        code = re.sub(r"\s*```$", "", code)
        code = code.strip()

        namespace = {
            "__builtins__": builtins.__dict__,
            "math": math,
            "random": random,
            "datetime": datetime,
            "sys": sys,
            "re": re,
            "json": json,
        }

        with (
            contextlib.redirect_stdout(output_buffer),
            contextlib.redirect_stderr(error_buffer),
        ):
            exec(code, namespace)

        printed_output = output_buffer.getvalue()
        error_output = error_buffer.getvalue()

        result = namespace.get("result", None)
        if result is None:
            for var_name in ["A", "total", "sum", "output", "answer", "final", "value"]:
                if var_name in namespace:
                    result = namespace[var_name]
                    break

        response = {
            "result": result,
            "output": printed_output if printed_output else None,
            "stderr": error_output if error_output else None,
            "success": True,
        }
    except SyntaxError as e:
        error_msg = f"Syntax Error on line {e.lineno}: {e.msg}\n{e.text}"
        response = {
            "error": error_msg,
            "error_type": "SyntaxError",
            "success": False,
        }
    except Exception as e:
        tb = e.__traceback__
        while tb is not None and tb.tb_frame.f_code is _main.__code__:
            tb = tb.tb_next
        response = {
            "error": str(e),
            "error_type": type(e).__name__,
            "traceback": "".join(traceback.format_exception(type(e), e, tb)),
            "success": False,
        }

    try:
        text = json.dumps(response)
        envelope = {"ok": True, "text": text}
    except Exception as exc:
        envelope = {"ok": False, "error": str(exc)}
    with open(out_path, "w", encoding="utf-8") as handle:
        handle.write(json.dumps(envelope))


_main()
