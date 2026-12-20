"""Capture `read_file`'s size ceiling and limited-read byte budget (ADR-284).

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_read_limits.py

Why the real tool: the difference between a whole-file read (256 KiB ceiling)
and a `limit` read (`min(256 KiB, budget * 4)` over the selected lines), the
order of the binary / encoding / size checks, and the streaming stop after the
requested range are only observable through `make_read_file_tool`. The files
are rebuilt deterministically from the recipe mirrored in
`tests/read_limits_test.rs`, so the fixture stores only the payloads.
"""

from __future__ import annotations

import codecs
import json
import os
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools import text_encoding as _text_encoding  # noqa: E402
from agent.tools.read_file import make_read_file_tool  # noqa: E402

# Rust has no charset-normalizer; capture the source's documented no-detector
# path (BOM + trial decodes), as `gen_tools.py` does.
_text_encoding._charset_normalizer_candidates = lambda raw: []  # noqa: E731

ROW = "x" * 100 + "\n"
GBK_PAIR = "第一行：中文\n第二行：内容\n"
UTF16_LINES = 2000


def build_files(root: Path) -> None:
    (root / "big.txt").write_bytes((ROW * 2600).encode("utf-8"))
    (root / "medium.txt").write_bytes((ROW * 1500).encode("utf-8"))
    (root / "small.txt").write_bytes(b"a\nb\nc\n")
    (root / "empty.txt").write_bytes(b"")
    (root / "binbig.bin").write_bytes(b"\x00" * 300000)
    (root / "bad.txt").write_bytes(b"ok1\nok2\nok3\n\xff\n")
    (root / "bad_far.txt").write_bytes(b"ok\n" * 3000 + b"\xff\n")
    (root / "gbk.txt").write_bytes((GBK_PAIR * 400).encode("gbk"))
    text16 = "".join(f"line {index}\n" for index in range(1, UTF16_LINES + 1))
    (root / "utf16.txt").write_bytes(
        codecs.BOM_UTF16_LE + text16.encode("utf-16-le")
    )


def scenario(root: Path, max_tokens: int, calls: list[tuple[str, dict]]) -> list[dict]:
    tool = make_read_file_tool(base_dir=str(root), max_tokens=max_tokens)
    return [
        {"name": name, "arguments": arguments, "result": tool(**arguments)}
        for name, arguments in calls
    ]


def main() -> None:
    root = Path(tempfile.mkdtemp())
    build_files(root)
    payload = {
        "_source": "agent.tools.read_file.make_read_file_tool (real handler)",
        "recipe": {
            "row": "x*100 + newline",
            "big_rows": 2600,
            "medium_rows": 1500,
            "gbk_pair": GBK_PAIR,
            "gbk_repeats": 400,
            "utf16_lines": UTF16_LINES,
        },
        "default_budget": scenario(
            root,
            25000,
            [
                ("big_full", {"file_path": "big.txt"}),
                ("big_limit", {"file_path": "big.txt", "offset": 1, "limit": 3}),
                ("medium_full", {"file_path": "medium.txt"}),
                ("medium_limit", {"file_path": "medium.txt", "offset": 100, "limit": 5}),
                ("empty_full", {"file_path": "empty.txt"}),
                ("empty_limit", {"file_path": "empty.txt", "limit": 5}),
                ("binary_big", {"file_path": "binbig.bin"}),
                ("unknown_big", {"file_path": "big.txt", "encoding": "NOPE"}),
                ("bad_limit", {"file_path": "bad.txt", "limit": 3}),
                ("bad_full", {"file_path": "bad.txt"}),
                ("bad_far_limit", {"file_path": "bad_far.txt", "limit": 3}),
                ("bad_far_full", {"file_path": "bad_far.txt"}),
                ("gbk_slice", {"file_path": "gbk.txt", "offset": 700, "limit": 3, "encoding": "gbk"}),
                ("utf16_slice", {"file_path": "utf16.txt", "offset": 500, "limit": 3}),
                ("offset_past_limit", {"file_path": "small.txt", "offset": 9, "limit": 2}),
            ],
        ),
        "small_budget": scenario(
            root,
            10,
            [
                ("small_budget_range", {"file_path": "medium.txt", "offset": 1, "limit": 3}),
            ],
        ),
    }
    target = HERE / "read_limits.json"
    target.write_text(
        json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8"
    )
    print("wrote", target.name, len(json.dumps(payload)))


if __name__ == "__main__":
    main()
