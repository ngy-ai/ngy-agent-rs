"""Capture checkpoint path arithmetic, parsers and live git scenarios.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/checkpoint-rs/fixtures/gen_checkpoint.py

Every expected value is produced by the real `agent.checkpoints` package. The
scenario cases drive the real store against throwaway workspace/root directories
and a real git binary; every file is written as raw LF bytes so line endings do
not depend on Python's text-mode translation.
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
from pathlib import Path

PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.checkpoints import CheckpointStore  # noqa: E402
from agent.checkpoints import git as cp_git  # noqa: E402
from agent.checkpoints import layout, records, snapshot  # noqa: E402

TASK = "task-one"
OTHER = "task-two"
WRITE = ("write_file", {"file_path": "app.py"})
SHELL = ("exec_command", {"command": "true"})


def write_bytes(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def record(store: CheckpointStore, task: str, tool: str, args: dict, mutate) -> None:
    store.begin(task, tool, args)
    mutate()
    store.end(task, tool, args)


def contents(workspace: Path, paths: list[str]) -> dict:
    out = {}
    for rel in paths:
        target = workspace / rel
        out[rel] = target.read_bytes().decode("utf-8") if target.is_file() else None
    return out


def layout_cases() -> dict:
    ref_inputs = [
        "task-one",
        "Task_01",
        "abc 123",
        "a/b:c~d^e?f*g[h]i",
        "slash/name",
        "x" * 40,
        "任务/一",
    ]
    branches = [
        {
            "task_id": task_id,
            "branch": layout.branch(task_id),
            "base_branch": layout.base_branch(task_id),
            "branch_ref": layout.branch_ref(task_id),
            "base_branch_ref": layout.base_branch_ref(task_id),
        }
        for task_id in ("task-one", "abc 123", "slash/name")
    ]
    workspace_keys = []
    for raw in (r"E:\work\Project", r"e:\work\project", "/tmp/Project", ""):
        workspace_path = Path(raw)
        workspace_keys.append(
            {
                "input": str(workspace_path),
                "windows": os.name == "nt",
                "expected": layout.workspace_key(workspace_path),
            }
        )
    return {
        "ref_components": [
            {"input": text, "expected": layout.ref_component(text)}
            for text in ref_inputs
        ],
        "branches": branches,
        "workspace_keys": workspace_keys,
        "exclude_lines": list(snapshot.exclude_lines()),
    }


def record_cases() -> dict:
    name_raws = [
        "M\0app.py\0A\0new.txt\0D\0old name.txt\0",
        "M\0路径/文件.txt\0",
        "R100\0only-status\0",
    ]
    numstat_raws = [
        "1\t1\tapp.py\0-\t-\tblob.bin\0",
        "2\t0\ta\tb.txt\0bad\0",
        "10\t5\tdir/file.py\0",
    ]
    change_cases = [
        records.Change("app.py", records.STATUS_MODIFIED, 3, 2, False),
        records.Change("new.txt", records.STATUS_ADDED, 1, 0, True),
        records.Change("old.txt", records.STATUS_DELETED, 0, 4, False),
    ]
    revert_cases = [
        records.RevertResult(),
        records.RevertResult(restored=["app.py"]),
        records.RevertResult(restored=["b.py"], conflicts=["app.py"], skipped=["c.py"]),
    ]
    return {
        "name_status": [
            {
                "raw": raw,
                "expected": [
                    list(item) for item in records.parse_name_status(raw.encode("utf-8"))
                ],
            }
            for raw in name_raws
        ],
        "numstat": [
            {
                "raw": raw,
                "expected": {
                    path: list(count)
                    for path, count in records.parse_numstat(raw.encode("utf-8")).items()
                },
            }
            for raw in numstat_raws
        ],
        "status_codes": [
            {"input": code, "expected": records.status_of(code)}
            for code in ("A", "D", "M", "R", "X", "")
        ],
        "changes": [item.to_dict() for item in change_cases],
        "reverts": [item.to_dict() for item in revert_cases],
        "excluded": [
            {"path": path, "expected": snapshot.excluded(path)}
            for path in (
                "app.py",
                "__pycache__/app.cpython-312.pyc",
                "pkg/__pycache__/x",
                "x/__pycache__/y/file.txt",
                "pkg/app.pyc",
                "pkg/app.pyo",
                "pkg/__pycache__",
                "notes.txt",
            )
        ],
    }


def pathspec_cases() -> list:
    with tempfile.TemporaryDirectory() as tmp:
        workspace = Path(tmp)
        write_bytes(workspace / "app.py", b"v0\n")
        repo = cp_git.GitRepo(workspace / "unused", workspace)
        writer = snapshot.SnapshotWriter(repo, workspace, __import__("threading").RLock())
        raw_cases = [
            ("write_file", {"file_path": "app.py"}),
            ("edit_file", {"file_path": "app.py"}),
            ("delete_file", {"file_path": "app.py"}),
            ("write_file", {"file_path": "<workspace>/app.py"}),
            ("write_file", {"file_path": "../outside.txt"}),
            ("write_file", {"file_path": ""}),
            ("write_file", {"file_path": "   "}),
            ("read_file", {"file_path": "app.py"}),
            ("exec_command", {"command": "echo hi"}),
            ("ask_user_question", {"questions": []}),
        ]
        out = []
        for tool, raw_args in raw_cases:
            args = {
                key: (
                    value.replace("<workspace>", str(workspace))
                    if isinstance(value, str)
                    else value
                )
                for key, value in raw_args.items()
            }
            result = writer.pathspec(tool, args)
            if result is snapshot.NOTHING:
                expected = {"kind": "nothing"}
            elif result is snapshot.WHOLE_TREE:
                expected = {"kind": "whole_tree"}
            else:
                expected = {"kind": "paths", "paths": list(result)}
            out.append({"tool": tool, "args": raw_args, "expected": expected})
        return out


def with_store(case) -> dict:
    with tempfile.TemporaryDirectory() as workspace_tmp, tempfile.TemporaryDirectory() as root_tmp:
        workspace = Path(workspace_tmp)
        store = CheckpointStore(workspace, Path(root_tmp))
        return case(store, workspace)


def scenario_modified(store, workspace):
    write_bytes(workspace / "app.py", b"v0\n")
    record(store, TASK, *WRITE, lambda: write_bytes(workspace / "app.py", b"v1\n"))
    changes = [item.to_dict() for item in store.changes(TASK)]
    diff = store.diff(TASK, "app.py")
    sides = store.sides(TASK, "app.py")
    result = store.revert(TASK).to_dict()
    after = contents(workspace, ["app.py"])
    remaining = [item.to_dict() for item in store.changes(TASK)]
    return {
        "changes": changes,
        "diff": diff,
        "sides": sides,
        "revert": result,
        "after_files": after,
        "remaining": remaining,
    }


def scenario_added(store, workspace):
    record(store, TASK, "write_file", {"file_path": "new.txt"},
           lambda: write_bytes(workspace / "new.txt", b"hello\n"))
    changes = [item.to_dict() for item in store.changes(TASK)]
    sides = store.sides(TASK, "new.txt")
    result = store.revert(TASK).to_dict()
    return {
        "changes": changes,
        "sides": sides,
        "revert": result,
        "after_files": contents(workspace, ["new.txt"]),
        "remaining": [item.to_dict() for item in store.changes(TASK)],
    }


def scenario_deleted(store, workspace):
    write_bytes(workspace / "app.py", b"v0\n")
    record(store, TASK, "delete_file", {"file_path": "app.py"},
           lambda: (workspace / "app.py").unlink())
    changes = [item.to_dict() for item in store.changes(TASK)]
    result = store.revert(TASK).to_dict()
    return {
        "changes": changes,
        "revert": result,
        "after_files": contents(workspace, ["app.py"]),
        "remaining": [item.to_dict() for item in store.changes(TASK)],
    }


def scenario_shell_created(store, workspace):
    record(store, TASK, *SHELL,
           lambda: write_bytes(workspace / "made-by-shell.txt", b"x\n"))
    changes = [item.to_dict() for item in store.changes(TASK)]
    result = store.revert(TASK).to_dict()
    return {
        "changes": changes,
        "revert": result,
        "after_files": contents(workspace, ["made-by-shell.txt"]),
        "remaining": [item.to_dict() for item in store.changes(TASK)],
    }


def scenario_excluded(store, workspace):
    def mutate():
        write_bytes(workspace / "__pycache__" / "app.cpython-312.pyc", b"\0\1\2")
    record(store, TASK, *SHELL, mutate)
    return {
        "changes": [item.to_dict() for item in store.changes(TASK)],
        "diff": store.diff(TASK, "__pycache__/app.cpython-312.pyc"),
    }


def scenario_conflict(store, workspace):
    write_bytes(workspace / "app.py", b"v0\n")
    record(store, TASK, *WRITE, lambda: write_bytes(workspace / "app.py", b"v1\n"))
    write_bytes(workspace / "app.py", b"user edit\n")
    changes = [item.to_dict() for item in store.changes(TASK)]
    result = store.revert(TASK).to_dict()
    return {
        "changes": changes,
        "revert": result,
        "after_files": contents(workspace, ["app.py"]),
        "remaining": [item.to_dict() for item in store.changes(TASK)],
    }


def scenario_force(store, workspace):
    write_bytes(workspace / "app.py", b"v0\n")
    record(store, TASK, *WRITE, lambda: write_bytes(workspace / "app.py", b"v1\n"))
    write_bytes(workspace / "app.py", b"user edit\n")
    result = store.revert(TASK, force=True).to_dict()
    return {
        "revert": result,
        "after_files": contents(workspace, ["app.py"]),
        "remaining": [item.to_dict() for item in store.changes(TASK)],
    }


def scenario_sequential(store, workspace):
    write_bytes(workspace / "app.py", b"v0\n")
    record(store, TASK, *WRITE, lambda: write_bytes(workspace / "app.py", b"v1\n"))
    record(store, TASK, *WRITE, lambda: write_bytes(workspace / "app.py", b"v2\n"))
    changes = [item.to_dict() for item in store.changes(TASK)]
    result = store.revert(TASK).to_dict()
    return {
        "changes": changes,
        "revert": result,
        "after_files": contents(workspace, ["app.py"]),
    }


def scenario_baseline_user_file(store, workspace):
    write_bytes(workspace / "first.txt", b"a\n")
    record(store, "earlier", "write_file", {"file_path": "first.txt"},
           lambda: write_bytes(workspace / "first.txt", b"b\n"))
    write_bytes(workspace / "app.py", b"user\n")
    record(store, TASK, *WRITE, lambda: write_bytes(workspace / "app.py", b"task\n"))
    changes = [item.to_dict() for item in store.changes(TASK)]
    result = store.revert(TASK).to_dict()
    return {
        "changes": changes,
        "revert": result,
        "after_files": contents(workspace, ["app.py", "first.txt"]),
    }


def scenario_partial(store, workspace):
    write_bytes(workspace / "app.py", b"v0\n")
    write_bytes(workspace / "second.py", b"s0\n")
    record(store, TASK, *WRITE, lambda: write_bytes(workspace / "app.py", b"v1\n"))
    record(store, TASK, "write_file", {"file_path": "second.py"},
           lambda: write_bytes(workspace / "second.py", b"s1\n"))
    result = store.revert(TASK, paths=["app.py"]).to_dict()
    return {
        "revert": result,
        "after_files": contents(workspace, ["app.py", "second.py"]),
        "remaining": [item.to_dict() for item in store.changes(TASK)],
    }


def live_scenarios() -> dict:
    cases = {
        "modified": scenario_modified,
        "added": scenario_added,
        "deleted": scenario_deleted,
        "shell_created": scenario_shell_created,
        "excluded": scenario_excluded,
        "conflict": scenario_conflict,
        "force": scenario_force,
        "sequential": scenario_sequential,
        "baseline_user_file": scenario_baseline_user_file,
        "partial": scenario_partial,
    }
    return {label: with_store(case) for label, case in cases.items()}


def main() -> None:
    if not cp_git.available():
        raise SystemExit("git is not available; checkpoint fixtures need it")
    payload = {
        "_source": "agent/checkpoints/*.py — real layout/records/snapshot/store calls",
        "layout": layout_cases(),
        "records": record_cases(),
        "pathspec": pathspec_cases(),
        "scenarios": live_scenarios(),
    }
    out = Path(__file__).resolve().parent / "checkpoint.json"
    out.write_text(json.dumps(payload, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(f"wrote {out.name} {out.stat().st_size} bytes")


if __name__ == "__main__":
    main()
