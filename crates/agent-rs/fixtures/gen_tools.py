"""Capture the Python tool handlers' observable answers as fixtures for agent-rs.

Run from anywhere (it chdirs to the Python repository root)::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe gen_tools.py

Output (next to this file):
  tools.json   scenarios: initial files, a sequence of tool calls and the answers
               the source handlers returned (tool outcome / dict payload).

Why drive the real factories instead of re-implementing them: the tool packages
are the behavior under port; the fixture is a snapshot of their exact payload
keys, wording, ordering and side effects on disk. Timing fields that depend on
the wall clock are normalised to 0 so both sides can compare byte for byte.
Paths inside the workspace stay relative, so the fixture is portable.
"""

from __future__ import annotations

import base64
import codecs
import json
import os
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.models import ToolOutcome  # noqa: E402
from agent.tools.delete_file import make_delete_file_tool  # noqa: E402
from agent.tools.edit_file import make_edit_file_tool  # noqa: E402
from agent.tools.exec_command import make_exec_tool  # noqa: E402
from agent.tools.file_access import FileAccessConfig  # noqa: E402
from agent.tools.glob import make_glob_tool  # noqa: E402
from agent.tools.grep import make_grep_tool  # noqa: E402
from agent.tools.read_file import make_read_file_tool  # noqa: E402
from agent.tools.read_ledger import ReadLedger  # noqa: E402
from agent.tools.todo_write import make_todo_write_tool  # noqa: E402
from agent.tools.write_file import make_write_file_tool  # noqa: E402


def write_json(name: str, payload) -> None:
    (HERE / name).write_text(
        json.dumps(payload, ensure_ascii=False, indent=1, default=str), encoding="utf-8"
    )
    print("wrote", name, len(json.dumps(payload)))


def normalize(value, root: Path | None = None):
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if key in ("duration_ms", "first_token_ms"):
                out[key] = 0
            else:
                out[key] = normalize(item, root)
        return out
    if isinstance(value, list):
        return [normalize(item, root) for item in value]
    if isinstance(value, str) and root is not None:
        parent = root.parent
        for candidate, token in (
            (root.as_posix(), "<ws>"),
            (str(root), "<ws>"),
            (parent.as_posix() + "/", "<parent>/"),
            (str(parent) + "\\", "<parent>/"),
        ):
            if candidate in value:
                value = value.replace(candidate, token)
    return value


def snapshot_tree(root: Path) -> dict:
    files = {}
    for path in sorted(root.rglob("*")):
        if path.is_file():
            rel = path.relative_to(root).as_posix()
            files[rel] = base64.b64encode(path.read_bytes()).decode("ascii")
    return files


def answer(result, root: Path) -> dict:
    if isinstance(result, ToolOutcome):
        details = normalize(result.details, root)
        category = result.event_category
        if category is not None:
            category = getattr(category, "value", category)
        return {
            "kind": "outcome",
            "model_text": normalize(result.model_text, root),
            "category": category,
            "title": normalize(result.event_title, root),
            "details": details,
        }
    return {"kind": "payload", "payload": normalize(result, root)}


def setup_files(root: Path, files: dict) -> None:
    for index, rel in enumerate(sorted(files)):
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(base64.b64decode(files[rel]))
        stamp = 1_600_000_000 + index * 100
        os.utime(path, (stamp, stamp))


def run_scenario(name: str, initial_files: dict, calls: list, factories: str) -> dict:
    tmp = Path(tempfile.mkdtemp())
    root = tmp / "ws"
    root.mkdir()
    setup_files(root, initial_files)
    base_dir = str(root)
    config = FileAccessConfig()
    ledger = ReadLedger()
    outcomes = []
    for tool, args in calls:
        if tool == "read_file":
            fn = make_read_file_tool(base_dir, access_config=config, ledger=ledger)
        elif tool == "write_file":
            fn = make_write_file_tool(base_dir, access_config=config, ledger=ledger)
        elif tool == "edit_file":
            fn = make_edit_file_tool(base_dir, access_config=config, ledger=ledger)
        elif tool == "delete_file":
            fn = make_delete_file_tool(base_dir, access_config=config, ledger=ledger)
        elif tool == "glob":
            fn = make_glob_tool(base_dir, access_config=config)
        elif tool == "grep":
            fn = make_grep_tool(base_dir, access_config=config)
        elif tool == "todo_write":
            fn = make_todo_write_tool()
        elif tool == "exec_command":
            fn = make_exec_tool(base_dir)
        else:
            raise AssertionError(f"unknown tool {tool}")
        try:
            result = fn(**args)
        except Exception as exc:  # noqa: BLE001 - surprising signatures are findings
            result = {"raised": f"{type(exc).__name__}: {exc}"}
        outcomes.append({"tool": tool, "args": args, "answer": answer(result, root)})
    return {
        "name": name,
        "initial_files": initial_files,
        "calls": outcomes,
        "after_files": snapshot_tree(root),
        "factories": factories,
    }


def b64(text: str | bytes) -> str:
    raw = text.encode("utf-8") if isinstance(text, str) else text
    return base64.b64encode(raw).decode("ascii")


def gen_tools() -> None:
    base_files = {
        "a.txt": b64("alpha\nbeta\ngamma\n"),
        "crlf.txt": b64("one\r\ntwo\r\n"),
        "bom.txt": b64(b"\xef\xbb\xbfhi\n"),
        "empty.txt": b64(""),
        "sub/b.py": b64("def foo():\n    return 1\n"),
        "sub/c.md": b64("# title\nfoo bar\n"),
        "sub/dup.txt": b64("same\nsame\n"),
    }
    binary_files = {**base_files, "bin.dat": b64(b"\x00\x01\x02\x03")}

    scenarios = [
        run_scenario(
            "read_basic",
            base_files,
            [
                ("read_file", {"file_path": "a.txt"}),
                ("read_file", {"file_path": "a.txt", "offset": 2, "limit": 1}),
                ("read_file", {"file_path": "a.txt", "offset": 9}),
                ("read_file", {"file_path": "missing.txt"}),
                ("read_file", {"file_path": "sub"}),
                ("read_file", {"file_path": "empty.txt"}),
                ("read_file", {"file_path": "bom.txt"}),
                ("read_file", {"file_path": "crlf.txt"}),
            ],
            "file",
        ),
        run_scenario(
            "read_errors",
            binary_files,
            [
                ("read_file", {"file_path": None}),
                ("read_file", {"file_path": ""}),
                ("read_file", {"file_path": 1}),
                ("read_file", {"file_path": "a.txt", "limit": 0}),
                ("read_file", {"file_path": "a.txt", "limit": -3}),
                ("read_file", {"file_path": "a.txt", "offset": "2"}),
                ("read_file", {"file_path": "a.txt", "encoding": 5}),
                ("read_file", {"file_path": "bin.dat"}),
                ("read_file", {"file_path": "../outside.txt"}),
            ],
            "file",
        ),
        run_scenario(
            "write_guard",
            base_files,
            [
                ("write_file", {"file_path": "new.txt", "content": "fresh\n"}),
                ("write_file", {"file_path": "a.txt", "content": "overwrite\n"}),
                ("read_file", {"file_path": "a.txt"}),
                ("write_file", {"file_path": "a.txt", "content": "overwrite\n"}),
                ("write_file", {"file_path": "no/such.txt", "content": "x"}),
                ("write_file", {"file_path": "a.txt", "content": 5}),
                ("write_file", {"file_path": "../escape.txt", "content": "x"}),
                ("write_file", {"file_path": "new2.txt", "content": "ok", "encoding": "nope"}),
            ],
            "file",
        ),
        run_scenario(
            "edit_guard",
            base_files,
            [
                ("edit_file", {"file_path": "a.txt", "old_string": "beta", "new_string": "BETA"}),
                ("edit_file", {"file_path": "a.txt", "old_string": "zzz", "new_string": "x"}),
                ("edit_file", {"file_path": "a.txt", "old_string": "a", "new_string": "x"}),
                ("edit_file", {"file_path": "a.txt", "old_string": "a", "new_string": "x", "replace_all": True}),
                ("edit_file", {"file_path": "missing.txt", "old_string": "a", "new_string": "x"}),
                ("edit_file", {"file_path": "a.txt", "old_string": "", "new_string": "x"}),
                ("edit_file", {"file_path": "a.txt", "old_string": "BETA"}),
                ("edit_file", {"file_path": "a.txt", "old_string": 1, "new_string": "x"}),
            ],
            "file",
        ),
        run_scenario(
            "edit_patch",
            {
                "notes.txt": b64("l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\n"),
                "multi.txt": b64("head\nfoo\nmid\nfoo\ntail\n"),
                "distant.txt": b64("x1\nL\nx2\nx3\nx4\nx5\nx6\nx7\nx8\nL\nx9\n"),
                "shift.txt": b64("a\nL\nc\nd\ne\nf\ng\nh\ni\nL\nk\n"),
                "crlf.txt": b64("a\r\nb\r\n"),
                "sub.txt": b64("xfooy\n"),
                "same.txt": b64("aaa\n"),
                "bom.txt": b64(b"\xef\xbb\xbfalpha\n"),
                "identical.txt": b64("alpha\n"),
                "windows.txt": b64("one\r\ntwo\r\n"),
            },
            [
                ("edit_file", {"file_path": "notes.txt", "old_string": "l4", "new_string": "X4"}),
                ("edit_file", {"file_path": "multi.txt", "old_string": "foo", "new_string": "bar", "replace_all": True}),
                ("edit_file", {"file_path": "distant.txt", "old_string": "L", "new_string": "M", "replace_all": True}),
                ("edit_file", {"file_path": "shift.txt", "old_string": "L", "new_string": "L1\nL2", "replace_all": True}),
                ("edit_file", {"file_path": "crlf.txt", "old_string": "a", "new_string": "x\ny"}),
                ("edit_file", {"file_path": "sub.txt", "old_string": "foo", "new_string": "bar"}),
                ("edit_file", {"file_path": "same.txt", "old_string": "a", "new_string": "b", "replace_all": True}),
                ("edit_file", {"file_path": "bom.txt", "old_string": "alpha", "new_string": "beta"}),
                ("edit_file", {"file_path": "identical.txt", "old_string": "alpha", "new_string": "alpha"}),
                ("edit_file", {"file_path": "notes.txt", "old_string": "l4", "new_string": 123}),
                ("edit_file", {"file_path": "notes.txt", "old_string": "l4", "new_string": "X4", "replace_all": "true"}),
                ("edit_file", {"file_path": "windows.txt", "old_string": "a\nb\n", "new_string": "x"}),
                ("edit_file", {"file_path": "windows.txt", "old_string": "one\r\ntwo\r\n", "new_string": "one\r\nTWO\r\n"}),
                ("edit_file", {"file_path": "windows.txt", "old_string": "one", "new_string": "1\n2"}),
            ],
            "file",
        ),
        run_scenario(
            "write_patch",
            {
                "lf.txt": b64("one\ntwo\n"),
                "crlf.txt": b64("a\r\nb\r\n"),
                "bom.txt": b64(b"\xef\xbb\xbfalpha\n"),
            },
            [
                ("read_file", {"file_path": "lf.txt"}),
                ("write_file", {"file_path": "lf.txt", "content": "ONE\nTWO\n"}),
                ("read_file", {"file_path": "crlf.txt"}),
                ("write_file", {"file_path": "crlf.txt", "content": "x\ny\n"}),
                ("read_file", {"file_path": "bom.txt"}),
                ("write_file", {"file_path": "bom.txt", "content": "beta\n"}),
            ],
            "file",
        ),
        run_scenario(
            "delete_guard",
            base_files,
            [
                ("delete_file", {"file_path": "a.txt"}),
                ("read_file", {"file_path": "a.txt"}),
                ("delete_file", {"file_path": "a.txt"}),
                ("delete_file", {"file_path": "a.txt"}),
                ("delete_file", {"file_path": "sub"}),
                ("delete_file", {"file_path": "../escape.txt"}),
            ],
            "file",
        ),
        run_scenario(
            "todo_cases",
            {},
            [
                ("todo_write", {"todos": []}),
                (
                    "todo_write",
                    {
                        "todos": [
                            {"content": "read", "status": "completed"},
                            {"content": "edit", "status": "in_progress"},
                            {"content": "test"},
                        ]
                    },
                ),
                ("todo_write", {"todos": [{"content": "", "status": "pending"}]}),
                ("todo_write", {"todos": [{"content": "x", "status": "bogus"}]}),
                (
                    "todo_write",
                    {"todos": [{"content": "a", "status": "in_progress"}, {"content": "b", "status": "in_progress"}]},
                ),
                ("todo_write", {"todos": "not json"}),
                ("todo_write", {"todos": '[{"content": "from json", "status": "pending"}]'}),
                ("todo_write", {}),
            ],
            "todo",
        ),
        run_scenario(
            "glob_basic",
            base_files,
            [
                ("glob", {"pattern": "*.txt"}),
                ("glob", {"pattern": "**/*.py"}),
                ("glob", {"pattern": "*.md", "path": "sub"}),
                ("glob", {"pattern": "**/*.txt"}),
                ("glob", {"pattern": ""}),
                ("glob", {"pattern": "*", "path": "missing"}),
            ],
            "file",
        ),
        run_scenario(
            "grep_basic",
            base_files,
            [
                ("grep", {"pattern": "foo"}),
                ("grep", {"pattern": "foo", "output_mode": "content"}),
                ("grep", {"pattern": "foo", "output_mode": "count"}),
                ("grep", {"pattern": "FOO", "case_insensitive": True, "output_mode": "content"}),
                ("grep", {"pattern": "none-such"}),
                ("grep", {"pattern": "foo", "glob": "*.py"}),
                ("grep", {"pattern": "same", "path": "sub/dup.txt", "output_mode": "content"}),
                ("grep", {"pattern": ""}),
            ],
            "file",
        ),
        run_scenario(
            "exec_cases",
            {},
            [
                ("exec_command", {"command": "echo hello"}),
                ("exec_command", {"command": ""}),
                ("exec_command", {"command": "echo hi", "timeout": "fast"}),
                ("exec_command", {"command": "echo hi", "run_in_background": "yes"}),
            ],
            "exec",
        ),
        run_scenario(
            "encoding_read",
            {
                "gbk.txt": b64("第一行：中文\n第二行：内容\n".encode("gbk")),
                "u16.txt": b64(codecs.BOM_UTF16_LE + "hello\n世界\n".encode("utf-16-le")),
                "bom8.txt": b64(codecs.BOM_UTF8 + b"alpha\n"),
            },
            [
                ("read_file", {"file_path": "gbk.txt"}),
                ("read_file", {"file_path": "gbk.txt", "encoding": "gbk"}),
                ("read_file", {"file_path": "gbk.txt", "encoding": "NOPE"}),
                ("read_file", {"file_path": "gbk.txt", "encoding": ""}),
                ("read_file", {"file_path": "gbk.txt", "offset": 2, "limit": 1, "encoding": "gbk"}),
                ("read_file", {"file_path": "u16.txt"}),
                ("read_file", {"file_path": "u16.txt", "encoding": 5}),
                ("read_file", {"file_path": "bom8.txt"}),
            ],
            "file",
        ),
        run_scenario(
            "encoding_edit",
            {
                "gbk.txt": b64("第一行：中文\n第二行：内容\n".encode("gbk")),
                "cp932.txt": b64(
                    "漢字".encode("cp932") + b"\x87\x90" + "です".encode("cp932")
                ),
                "bom16.txt": b64(codecs.BOM_UTF16_LE + "alpha\n".encode("utf-16-le")),
            },
            [
                ("edit_file", {"file_path": "gbk.txt", "old_string": "第二行", "new_string": "第二行(改)", "encoding": "gbk"}),
                ("edit_file", {"file_path": "gbk.txt", "old_string": "不存在", "new_string": "x", "encoding": "gbk"}),
                ("edit_file", {"file_path": "gbk.txt", "old_string": "第一行", "new_string": "第一行😀", "encoding": "gbk"}),
                ("edit_file", {"file_path": "cp932.txt", "old_string": "≒", "new_string": "X", "encoding": "cp932"}),
                ("edit_file", {"file_path": "cp932.txt", "old_string": "漢字", "new_string": "漢字X", "encoding": "cp932"}),
                ("edit_file", {"file_path": "cp932.txt", "old_string": "です", "new_string": "😀", "encoding": "cp932"}),
                ("edit_file", {"file_path": "bom16.txt", "old_string": "alpha", "new_string": "beta"}),
                ("edit_file", {"file_path": "gbk.txt", "old_string": "第二行", "new_string": "第二行", "encoding": "nope"}),
            ],
            "file",
        ),
        run_scenario(
            "encoding_write",
            {
                "gbk.txt": b64("第一行：内容\n".encode("gbk")),
                "bom16.txt": b64(codecs.BOM_UTF16_LE + "alpha\n".encode("utf-16-le")),
            },
            [
                ("write_file", {"file_path": "new_gbk.txt", "content": "第一行：内容\n", "encoding": "gbk"}),
                ("read_file", {"file_path": "new_gbk.txt", "encoding": "gbk"}),
                ("write_file", {"file_path": "new_gbk.txt", "content": "第二行：新内容\n", "encoding": "gbk"}),
                ("write_file", {"file_path": "new_gbk.txt", "content": "内容😀\n", "encoding": "gbk"}),
                ("read_file", {"file_path": "bom16.txt"}),
                ("write_file", {"file_path": "bom16.txt", "content": "beta\n", "encoding": "utf-8"}),
                ("write_file", {"file_path": "new_sig.txt", "content": "hi\n", "encoding": "utf-8-sig"}),
                ("write_file", {"file_path": "new_u16.txt", "content": "hi\n", "encoding": "utf-16"}),
            ],
            "file",
        ),
        run_scenario(
            "encoding_grep",
            {
                "u16.txt": b64(codecs.BOM_UTF16_LE + "hello world\n世界\n".encode("utf-16-le")),
                "bad.txt": b64(b"hello \xff world\n"),
            },
            [
                ("grep", {"pattern": "hello", "output_mode": "content"}),
                ("grep", {"pattern": "世界", "output_mode": "content"}),
                ("grep", {"pattern": "world", "output_mode": "content"}),
            ],
            "file",
        ),
        run_scenario(
            "encoding_exec",
            {"out.bin": b64("第一行：中文\n".encode("gbk"))},
            [
                (
                    "exec_command",
                    {
                        "command": "python -c \"import sys;sys.stdout.buffer.write(open('out.bin','rb').read())\""
                    },
                ),
            ],
            "exec",
        ),
        run_scenario(
            "encoding_cp1251",
            {
                "cp1251.txt": b64("Привет, мир!\nВторая строка.\n".encode("cp1251")),
            },
            [
                ("read_file", {"file_path": "cp1251.txt"}),
                ("read_file", {"file_path": "cp1251.txt", "encoding": "cp1251"}),
                (
                    "edit_file",
                    {
                        "file_path": "cp1251.txt",
                        "old_string": "Привет",
                        "new_string": "Здравствуй",
                        "encoding": "cp1251",
                    },
                ),
                ("read_file", {"file_path": "cp1251.txt", "encoding": "windows-1251"}),
                (
                    "write_file",
                    {
                        "file_path": "new_cp1251.txt",
                        "content": "Новый файл\n",
                        "encoding": "windows-1251",
                    },
                ),
                ("read_file", {"file_path": "new_cp1251.txt", "encoding": "cp1251"}),
            ],
            "file",
        ),
        run_scenario(
            "encoding_extra",
            {
                "arabic.txt": b64("Café مرحبا\n".encode("mac_arabic")),
                "escaped.txt": b64(b"a\\nb\\u65e5\\U0001F600\n"),
                "latin.txt": b64(b"Caf\xe9\n"),
            },
            [
                ("read_file", {"file_path": "arabic.txt", "encoding": "mac_arabic"}),
                (
                    "edit_file",
                    {
                        "file_path": "arabic.txt",
                        "old_string": "مرحبا",
                        "new_string": "أهلا",
                        "encoding": "mac-arabic",
                    },
                ),
                ("read_file", {"file_path": "arabic.txt", "encoding": "mac_arabic"}),
                ("read_file", {"file_path": "escaped.txt", "encoding": "unicode_escape"}),
                ("read_file", {"file_path": "latin.txt", "encoding": "charmap"}),
                (
                    "write_file",
                    {
                        "file_path": "palm.txt",
                        "content": "Café €\n",
                        "encoding": "palmos",
                    },
                ),
                ("read_file", {"file_path": "palm.txt", "encoding": "palmos"}),
            ],
            "file",
        ),
    ]
    write_json("tools.json", {"scenarios": scenarios})


if __name__ == "__main__":
    gen_tools()
