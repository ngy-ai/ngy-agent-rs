"""Generate code_api.json by driving the original Python coding-mode routes.

Run with the original project's interpreter:
    .venv/Scripts/python.exe rust/crates/code-rs/fixtures/gen_code_fixture.py

The fixture describes the workspace tree so the Rust test can recreate the
same folder, then records every request/response pair produced by the real
route functions (including HTTPException status/detail refusals).
"""

from __future__ import annotations

import asyncio
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve()
REPO = HERE.parents[3]
SOURCE = Path(os.environ.get("NGY_PY_AGENT") or (REPO.parent / "ngy-py-agent"))
sys.path.insert(0, str(SOURCE))

from fastapi import HTTPException  # noqa: E402

from commons import state  # noqa: E402
from commons.schemas import (  # noqa: E402
    CodeEntryCreateRequest,
    CodeFileWriteRequest,
    CodeRenameRequest,
)
from routes import code_api, code_paths  # noqa: E402


WORKSPACE_SPEC = {
    "dirs": [
        "src",
        "src/nested",
        "node_modules",
        "node_modules/pkg",
        "dist",
        "target",
        "empty",
        "__pycache__",
        "newdir",
    ],
    "files": {
        "README.md": {"text": "# Readme\nhello Needle here\nsecond line\n"},
        "src/main.py": {"text": "def main():\n    print('needle')\n"},
        "src/nested/deep.txt": {"text": "NEEDLE upper\r\nthird line\r\n"},
        "src/other.rs": {"text": "fn main() {}\n"},
        "root.pyc": {"text": "needle in pyc\n"},
        "node_modules/pkg/index.js": {"text": "needle in dependencies\n"},
        "bad_utf8.txt": {"hex": "6f6b20ff206e6565646c650d0a"},
        "binary.dat": {"hex": "00112261736b0a"},
        "empty.txt": {"text": ""},
        "big.txt": {"repeat": {"byte": 97, "count": 2000001}},
        "large_search.txt": {"repeat": {"byte": 110, "count": 600000}},
    },
}


def build_tree(base: Path, spec: dict) -> None:
    base.mkdir(parents=True, exist_ok=True)
    for relative in spec.get("dirs", []):
        (base / relative).mkdir(parents=True, exist_ok=True)
    for relative, content in spec.get("files", {}).items():
        target = base / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        if "text" in content:
            target.write_bytes(content["text"].encode("utf-8"))
        elif "hex" in content:
            target.write_bytes(bytes.fromhex(content["hex"]))
        elif "repeat" in content:
            repeat = content["repeat"]
            target.write_bytes(bytes([repeat["byte"]]) * repeat["count"])
        else:
            raise ValueError(f"unknown file spec: {content}")


class FakeStore:
    def __init__(self, workspaces: dict):
        self._workspaces = workspaces

    def get_workspace(self, workspace_id: str):
        return self._workspaces.get(workspace_id)


def normalize(value, root: Path):
    if isinstance(value, dict):
        return {key: normalize(item, root) for key, item in value.items()}
    if isinstance(value, list):
        return [normalize(item, root) for item in value]
    if isinstance(value, str):
        return value.replace(str(root), "{ROOT}")
    return value


def record_error(error: HTTPException) -> dict:
    return {"error": {"status": error.status_code, "detail": error.detail}}


def request(fn, *args):
    try:
        return fn(*args)
    except HTTPException as error:  # noqa: PERF203
        return record_error(error)


def run_endpoint(coro_factory, *args):
    async def runner():
        return await coro_factory(*args)

    try:
        return asyncio.run(runner())
    except HTTPException as error:
        return record_error(error)


def dump_model(value):
    if hasattr(value, "model_dump"):
        return value.model_dump()
    return value


def generate_requests(ws: Path, base: Path) -> dict:
    state.ROOT_DIR = str(base)
    state.monitor_store = FakeStore(
        {
            "ws1": {"workspace_id": "ws1", "root_path": str(ws)},
            "wsrel": {"workspace_id": "wsrel", "root_path": ws.name},
            "wsmissing": {"workspace_id": "wsmissing", "root_path": "does_not_exist_here"},
            "wsempty": {"workspace_id": "wsempty", "root_path": "   "},
        }
    )

    def tree(workspace_id, path):
        def call():
            return code_api.read_tree(workspace_id=workspace_id, path=path)

        result = run_endpoint(call)
        result = dump_model(result)
        if isinstance(result, dict) and "root_path" in result:
            result["root_path"] = "{ROOT}" if result["root_path"] == str(ws) else result["root_path"]
        return result

    def read_file(workspace_id, path):
        def call():
            return code_api.read_file(workspace_id=workspace_id, path=path)

        return dump_model(run_endpoint(call))

    def write_file(workspace_id, path, content):
        def call():
            return code_api.write_file(
                CodeFileWriteRequest(workspace_id=workspace_id, path=path, content=content)
            )

        return dump_model(run_endpoint(call))

    def delete_file(workspace_id, path):
        def call():
            return code_api.delete_file(workspace_id=workspace_id, path=path)

        return request(call)

    def create_entry(workspace_id, path, is_dir):
        def call():
            return code_api.create_entry(
                CodeEntryCreateRequest(workspace_id=workspace_id, path=path, is_dir=is_dir)
            )

        return dump_model(request(call))

    def rename_entry(workspace_id, path, name):
        def call():
            return code_api.rename_entry(
                CodeRenameRequest(workspace_id=workspace_id, path=path, name=name)
            )

        return dump_model(request(call))

    def search(workspace_id, q, limit=100):
        def call():
            return code_api.search_files(workspace_id=workspace_id, q=q, limit=limit)

        return dump_model(run_endpoint(call))

    def git(workspace_id):
        def call():
            return code_api.git_status(workspace_id=workspace_id)

        return dump_model(run_endpoint(call))

    commands = []

    def add(name, op, args, expected):
        commands.append(
            {
                "name": name,
                "op": op,
                "args": args,
                "expected": normalize(expected, ws),
            }
        )

    add("tree root", "tree", {"workspace_id": "ws1", "path": ""}, tree("ws1", ""))
    add("tree src", "tree", {"workspace_id": "ws1", "path": "src"}, tree("ws1", "src"))
    add(
        "tree backslash path",
        "tree",
        {"workspace_id": "ws1", "path": "src\\nested"},
        tree("ws1", "src\\nested"),
    )
    add(
        "tree explicit skipped dir",
        "tree",
        {"workspace_id": "ws1", "path": "node_modules"},
        tree("ws1", "node_modules"),
    )
    add("tree missing", "tree", {"workspace_id": "ws1", "path": "nope"}, tree("ws1", "nope"))
    add("tree file is not folder", "tree", {"workspace_id": "ws1", "path": "README.md"}, tree("ws1", "README.md"))
    add("tree traversal", "tree", {"workspace_id": "ws1", "path": "../"}, tree("ws1", "../"))
    add(
        "tree nested traversal",
        "tree",
        {"workspace_id": "ws1", "path": "src/../../outside"},
        tree("ws1", "src/../../outside"),
    )
    add("tree relative workspace root", "tree", {"workspace_id": "wsrel", "path": ""}, tree("wsrel", ""))
    add("tree missing workspace", "tree", {"workspace_id": "nope", "path": ""}, tree("nope", ""))
    add("tree workspace no root", "tree", {"workspace_id": "wsempty", "path": ""}, tree("wsempty", ""))
    add(
        "tree workspace root absent",
        "tree",
        {"workspace_id": "wsmissing", "path": ""},
        tree("wsmissing", ""),
    )

    add("read readme", "read_file", {"workspace_id": "ws1", "path": "README.md"}, read_file("ws1", "README.md"))
    add("read main", "read_file", {"workspace_id": "ws1", "path": "src/main.py"}, read_file("ws1", "src/main.py"))
    add(
        "read bad utf8",
        "read_file",
        {"workspace_id": "ws1", "path": "bad_utf8.txt"},
        read_file("ws1", "bad_utf8.txt"),
    )
    add("read empty", "read_file", {"workspace_id": "ws1", "path": "empty.txt"}, read_file("ws1", "empty.txt"))
    add("read binary", "read_file", {"workspace_id": "ws1", "path": "binary.dat"}, read_file("ws1", "binary.dat"))
    add("read too large", "read_file", {"workspace_id": "ws1", "path": "big.txt"}, read_file("ws1", "big.txt"))
    add("read missing", "read_file", {"workspace_id": "ws1", "path": "missing.txt"}, read_file("ws1", "missing.txt"))
    add("read folder", "read_file", {"workspace_id": "ws1", "path": "src"}, read_file("ws1", "src"))
    add("read traversal", "read_file", {"workspace_id": "ws1", "path": "../x"}, read_file("ws1", "../x"))

    add(
        "write nested unicode",
        "write_file",
        {"workspace_id": "ws1", "path": "notes/new/hello.txt", "content": "héllo\n世界\n"},
        write_file("ws1", "notes/new/hello.txt", "héllo\n世界\n"),
    )
    add(
        "read written file",
        "read_file",
        {"workspace_id": "ws1", "path": "notes/new/hello.txt"},
        read_file("ws1", "notes/new/hello.txt"),
    )
    add(
        "overwrite file",
        "write_file",
        {"workspace_id": "ws1", "path": "src/main.py", "content": "print('saved')\n"},
        write_file("ws1", "src/main.py", "print('saved')\n"),
    )
    add("read overwritten", "read_file", {"workspace_id": "ws1", "path": "src/main.py"}, read_file("ws1", "src/main.py"))
    add("write folder", "write_file", {"workspace_id": "ws1", "path": "src", "content": "x"}, write_file("ws1", "src", "x"))
    add("write traversal", "write_file", {"workspace_id": "ws1", "path": "../evil.txt", "content": "x"}, write_file("ws1", "../evil.txt", "x"))

    add("delete missing", "delete_file", {"workspace_id": "ws1", "path": "missing.txt"}, delete_file("ws1", "missing.txt"))
    add("delete folder", "delete_file", {"workspace_id": "ws1", "path": "src"}, delete_file("ws1", "src"))
    add("delete pyc", "delete_file", {"workspace_id": "ws1", "path": "root.pyc"}, delete_file("ws1", "root.pyc"))
    add("delete pyc again", "delete_file", {"workspace_id": "ws1", "path": "root.pyc"}, delete_file("ws1", "root.pyc"))

    add("create file", "create_entry", {"workspace_id": "ws1", "path": "fresh.txt", "is_dir": False}, create_entry("ws1", "fresh.txt", False))
    add("create file conflict", "create_entry", {"workspace_id": "ws1", "path": "fresh.txt", "is_dir": False}, create_entry("ws1", "fresh.txt", False))
    add("create folder nested", "create_entry", {"workspace_id": "ws1", "path": "newdir/sub", "is_dir": True}, create_entry("ws1", "newdir/sub", True))
    add("create existing folder", "create_entry", {"workspace_id": "ws1", "path": "src", "is_dir": True}, create_entry("ws1", "src", True))
    add("create root conflict", "create_entry", {"workspace_id": "ws1", "path": ".", "is_dir": True}, create_entry("ws1", ".", True))
    add("create traversal", "create_entry", {"workspace_id": "ws1", "path": "../evil.txt", "is_dir": False}, create_entry("ws1", "../evil.txt", False))

    add("rename file", "rename_entry", {"workspace_id": "ws1", "path": "fresh.txt", "name": " fresh2.txt "}, rename_entry("ws1", "fresh.txt", " fresh2.txt "))
    add("rename same name", "rename_entry", {"workspace_id": "ws1", "path": "fresh2.txt", "name": "fresh2.txt"}, rename_entry("ws1", "fresh2.txt", "fresh2.txt"))
    add("rename missing", "rename_entry", {"workspace_id": "ws1", "path": "nope.txt", "name": "x"}, rename_entry("ws1", "nope.txt", "x"))
    add("rename invalid slash", "rename_entry", {"workspace_id": "ws1", "path": "fresh2.txt", "name": "a/b"}, rename_entry("ws1", "fresh2.txt", "a/b"))
    add("rename invalid dots", "rename_entry", {"workspace_id": "ws1", "path": "fresh2.txt", "name": ".."}, rename_entry("ws1", "fresh2.txt", ".."))
    add("rename root", "rename_entry", {"workspace_id": "ws1", "path": ".", "name": "x"}, rename_entry("ws1", ".", "x"))
    add("rename conflict", "rename_entry", {"workspace_id": "ws1", "path": "fresh2.txt", "name": "README.md"}, rename_entry("ws1", "fresh2.txt", "README.md"))
    add("rename folder", "rename_entry", {"workspace_id": "ws1", "path": "newdir/sub", "name": "renamed_sub"}, rename_entry("ws1", "newdir/sub", "renamed_sub"))

    add("search needle", "search", {"workspace_id": "ws1", "q": "needle", "limit": 100}, search("ws1", "needle"))
    add("search NEedle", "search", {"workspace_id": "ws1", "q": "NEedle", "limit": 100}, search("ws1", "NEedle"))
    add("search filename", "search", {"workspace_id": "ws1", "q": "deep", "limit": 100}, search("ws1", "deep"))
    add("search none", "search", {"workspace_id": "ws1", "q": "zzz-not-found", "limit": 100}, search("ws1", "zzz-not-found"))
    add("search limit one", "search", {"workspace_id": "ws1", "q": "needle", "limit": 1}, search("ws1", "needle", 1))
    add("search skipped dirs", "search", {"workspace_id": "ws1", "q": "dependencies", "limit": 100}, search("ws1", "dependencies"))
    add("search bad utf8", "search", {"workspace_id": "ws1", "q": "ok", "limit": 100}, search("ws1", "ok"))
    add("search empty query response", "search", {"workspace_id": "ws1", "q": "", "limit": 100}, search("ws1", ""))

    add("git not repo", "git", {"workspace_id": "ws1"}, git("ws1"))

    return {"commands": commands}


def git_fixture(base: Path) -> dict:
    repo = base / "git_repo"
    repo.mkdir(parents=True, exist_ok=True)
    env = {
        **os.environ,
        "GIT_AUTHOR_NAME": "Fixture",
        "GIT_AUTHOR_EMAIL": "fixture@example.com",
        "GIT_COMMITTER_NAME": "Fixture",
        "GIT_COMMITTER_EMAIL": "fixture@example.com",
    }

    def run(*args):
        return subprocess.run(
            ["git", "-C", str(repo), *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            env=env,
            check=False,
        )

    def status_output():
        return run("status", "--porcelain=v1", "-b", "--untracked-files=all").stdout

    outputs = []
    run("init", "-b", "main")
    (repo / "untracked.txt").write_text("one\n", encoding="utf-8")
    raw = status_output()
    outputs.append({"raw": raw, "parsed": code_api._parse_git_status(raw).model_dump()})

    run("add", "untracked.txt")
    run("commit", "-m", "initial")
    (repo / "untracked.txt").write_text("one\nmodified\n", encoding="utf-8")
    (repo / "staged.txt").write_text("staged\n", encoding="utf-8")
    run("add", "staged.txt")
    (repo / "new file.txt").write_text("new\n", encoding="utf-8")
    raw = status_output()
    outputs.append({"raw": raw, "parsed": code_api._parse_git_status(raw).model_dump()})

    run("mv", "staged.txt", "renamed.txt")
    raw = status_output()
    outputs.append({"raw": raw, "parsed": code_api._parse_git_status(raw).model_dump()})

    parsed_cases = []
    for raw in [
        "## No commits yet on main\n?? a.txt\n",
        "## main...origin/main [ahead 2]\n M a.txt\nR  old.txt -> new.txt\n",
        '## HEAD (no branch)\n?? "quoted file.txt"\n',
        "## feat/x...origin/feat/x [gone]\nA  added.txt\n D deleted.txt\n",
        "\n",
    ]:
        parsed_cases.append({"raw": raw, "parsed": code_api._parse_git_status(raw).model_dump()})

    return {"status_outputs": outputs, "parse_cases": parsed_cases}


def main() -> None:
    base = Path(tempfile.mkdtemp(prefix="code_fixture_"))
    try:
        ws = base / "workspace"
        build_tree(ws, WORKSPACE_SPEC)
        requests = generate_requests(ws, base)
        git = git_fixture(base)
        target = Path(__file__).resolve().parent / "code_api.json"
        payload = {
            "workspace_spec": WORKSPACE_SPEC,
            "requests": requests,
            "git": git,
        }
        target.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {target} ({len(requests['commands'])} requests)")
    finally:
        shutil.rmtree(base, ignore_errors=True)


if __name__ == "__main__":
    main()
