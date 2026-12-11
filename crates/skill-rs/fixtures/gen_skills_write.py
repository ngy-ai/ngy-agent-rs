"""Dump what the two **write** routes of the skills library do to the file system.

The read half is pinned by `dao-rs/fixtures/gen_skills.py`. This half is about the
two endpoints that change folders rather than rows:

    POST   /api/skills/import      copy a local folder into a root
    DELETE /api/skills/{name}      remove one skill folder (optionally from one root)

Neither touches SQLite, so the evidence cannot be "the row the store wrote" — it
is **the tree afterwards**. Every case therefore seeds a folder tree, calls the
real route through `TestClient`, and records:

* the status and, for 200, the response body with the temporary folder replaced by
  `<base>`; for a refusal, the route's own sentence plus a coarse `reason`
  (`not-found` / `conflict` / `store`) that the port compares instead of the
  English text (see ADR-035);
* every folder and every file under the base, as POSIX paths, with file contents
  in hex — so a copied byte, a missing empty folder and a leftover skill are all
  visible in one comparison.

Each case gets its own temporary folder and its own database, and the roots are
saved through `PUT /api/admin/skills-roots` so `resolve_skills_roots` answers the
way it answers for a real installation.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/crates/skill-rs/fixtures/gen_skills_write.py
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi.testclient import TestClient  # noqa: E402

import main  # noqa: E402
from commons import state  # noqa: E402
from dao import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("skills_write.json")

SKILL_MD = "---\nname: Fresh Skill\ndescription: fresh from disk\n---\nbody line\n"

# The seed most cases start from: two roots, one of them the default, each holding
# a skill so that "which root" is a question with a visible answer.
TWO_ROOTS = {
    "dirs": ["root0/alpha", "root1/beta", "incoming/fresh"],
    "files": {
        "root0/alpha/SKILL.md": "---\nname: Alpha\n---\n",
        "root1/beta/SKILL.md": "---\nname: Beta\n---\n",
        "incoming/fresh/SKILL.md": SKILL_MD,
        "incoming/fresh/notes.md": "a note\n",
    },
}

CASES: list[dict] = [
    # ------------------------------------------------------------- import
    {
        "op": "import",
        "label": "folder with SKILL.md is copied into the default root",
        "roots": [("root0", True), ("root1", False)],
        "tree": TWO_ROOTS,
        "request": {"source_path": "<base>/incoming/fresh"},
    },
    {
        "op": "import",
        "label": "the default root wins over the first one",
        "roots": [("root0", False), ("root1", True)],
        "tree": TWO_ROOTS,
        "request": {"source_path": "<base>/incoming/fresh"},
    },
    {
        "op": "import",
        "label": "nested folders, an empty folder, hidden entries and a non-UTF-8 file ride along",
        "roots": [("root0", True)],
        "tree": {
            "dirs": ["root0", "incoming/rich/docs/deep", "incoming/rich/empty", "incoming/rich/.hidden-dir"],
            "files": {
                "incoming/rich/SKILL.md": SKILL_MD,
                "incoming/rich/docs/deep/guide.md": "# deep\n",
                "incoming/rich/.hidden-dir/inside.txt": "hidden\n",
                "incoming/rich/.dotfile": "dot\n",
                "incoming/rich/logo.bin": {"hex": "00fffe0a80"},
            },
        },
        "request": {"source_path": "<base>/incoming/rich"},
    },
    {
        "op": "import",
        "label": "source spelled with a trailing separator",
        "roots": [("root0", True)],
        "tree": TWO_ROOTS,
        "request": {"source_path": "<base>/incoming/fresh/"},
    },
    {
        "op": "import",
        "label": "source spelled through a parent segment",
        "roots": [("root0", True)],
        "tree": TWO_ROOTS,
        "request": {"source_path": "<base>/incoming/../incoming/fresh"},
    },
    {
        "op": "import",
        "label": "source folder that does not exist",
        "roots": [("root0", True)],
        "tree": TWO_ROOTS,
        "request": {"source_path": "<base>/incoming/missing"},
    },
    {
        "op": "import",
        "label": "source is a file, not a folder",
        "roots": [("root0", True)],
        "tree": {
            "dirs": ["root0"],
            "files": {"incoming/loose.md": "x\n"},
        },
        "request": {"source_path": "<base>/incoming/loose.md"},
    },
    {
        "op": "import",
        "label": "a blank source names the current folder, which is the root itself",
        "roots": [("root0", True)],
        "tree": TWO_ROOTS,
        "request": {"source_path": "   "},
    },
    {
        "op": "import",
        "label": "a skill of that name already exists",
        "roots": [("root0", True)],
        "tree": {
            "dirs": ["root0/alpha", "incoming/alpha"],
            "files": {
                "root0/alpha/SKILL.md": "---\nname: Alpha\n---\n",
                "incoming/alpha/SKILL.md": SKILL_MD,
            },
        },
        "request": {"source_path": "<base>/incoming/alpha"},
    },
    {
        "op": "import",
        "label": "the name is taken by a plain file",
        "roots": [("root0", True)],
        "tree": {
            "dirs": ["root0", "incoming/taken"],
            "files": {
                "root0/taken": "not a folder\n",
                "incoming/taken/SKILL.md": SKILL_MD,
            },
        },
        "request": {"source_path": "<base>/incoming/taken"},
    },
    {
        "op": "import",
        "label": "an explicit root is used instead of the default",
        "roots": [("root0", True), ("root1", False)],
        "tree": TWO_ROOTS,
        "request": {"source_path": "<base>/incoming/fresh", "root": "<base>/root1"},
    },
    {
        "op": "import",
        "label": "the explicit root is spelled with a trailing separator",
        "roots": [("root0", True), ("root1", False)],
        "tree": TWO_ROOTS,
        "request": {"source_path": "<base>/incoming/fresh", "root": "<base>/root1/"},
    },
    {
        "op": "import",
        "label": "a root folder that does not exist yet is created",
        "roots": [("root0", True)],
        "tree": {"dirs": ["root0"], "files": {"incoming/fresh/SKILL.md": SKILL_MD}},
        "request": {"source_path": "<base>/incoming/fresh", "root": "<base>/root9/deeper"},
    },
    {
        "op": "import",
        "label": "a unicode folder name survives as the skill name",
        "roots": [("root0", True)],
        "tree": {"dirs": ["root0", "incoming/中文 技能"], "files": {"incoming/中文 技能/SKILL.md": SKILL_MD}},
        "request": {"source_path": "<base>/incoming/中文 技能"},
    },
    {
        "op": "import",
        "label": "an empty folder becomes an empty skill",
        "roots": [("root0", True)],
        "tree": {"dirs": ["root0", "incoming/hollow"]},
        "request": {"source_path": "<base>/incoming/hollow"},
    },
    {
        "op": "import",
        "label": "a root that is a plain file fails while making the folder",
        "roots": [("root0", True)],
        "tree": {"dirs": ["root0"], "files": {"incoming/fresh/SKILL.md": SKILL_MD, "afile": "x\n"}},
        "request": {"source_path": "<base>/incoming/fresh", "root": "<base>/afile"},
    },
    # ------------------------------------------------------------- delete
    {
        "op": "delete",
        "label": "deletes from the root that holds it",
        "roots": [("root0", True), ("root1", False)],
        "tree": TWO_ROOTS,
        "request": {"name": "alpha"},
    },
    {
        "op": "delete",
        "label": "two roots hold the name; the named root loses it",
        "roots": [("root0", True), ("root1", False)],
        "tree": {
            "dirs": ["root0/shared", "root1/shared"],
            "files": {
                "root0/shared/SKILL.md": "---\nname: First\n---\n",
                "root1/shared/SKILL.md": "---\nname: Second\n---\n",
            },
        },
        "request": {"name": "shared", "root": "<base>/root1"},
    },
    {
        "op": "delete",
        "label": "the first root wins when no root is named",
        "roots": [("root0", False), ("root1", True)],
        "tree": {
            "dirs": ["root0/shared", "root1/shared"],
            "files": {
                "root0/shared/SKILL.md": "---\nname: First\n---\n",
                "root1/shared/SKILL.md": "---\nname: Second\n---\n",
            },
        },
        "request": {"name": "shared"},
    },
    {
        "op": "delete",
        "label": "a root spelled in another case is still the same root",
        "roots": [("root0", True), ("root1", False)],
        "tree": {
            "dirs": ["root0/shared", "root1/shared"],
            "files": {
                "root0/shared/SKILL.md": "---\nname: First\n---\n",
                "root1/shared/SKILL.md": "---\nname: Second\n---\n",
            },
        },
        "request": {"name": "shared", "root": "<base>/ROOT1"},
    },
    {
        "op": "delete",
        "label": "a root spelled with a trailing separator is still the same root",
        "roots": [("root0", True), ("root1", False)],
        "tree": {
            "dirs": ["root0/shared", "root1/shared"],
            "files": {
                "root0/shared/SKILL.md": "---\nname: First\n---\n",
                "root1/shared/SKILL.md": "---\nname: Second\n---\n",
            },
        },
        "request": {"name": "shared", "root": "<base>/root1/"},
    },
    {
        "op": "delete",
        "label": "the named root does not hold the name",
        "roots": [("root0", True), ("root1", False)],
        "tree": TWO_ROOTS,
        "request": {"name": "alpha", "root": "<base>/root1"},
    },
    {
        "op": "delete",
        "label": "a name that no root holds",
        "roots": [("root0", True)],
        "tree": TWO_ROOTS,
        "request": {"name": "ghost"},
    },
    {
        "op": "delete",
        "label": "a nested skill goes together with everything inside it",
        "roots": [("root0", True)],
        "tree": {
            "dirs": ["root0/deep/docs/inner", "root0/keeper"],
            "files": {
                "root0/deep/SKILL.md": SKILL_MD,
                "root0/deep/docs/inner/page.md": "page\n",
                "root0/keeper/SKILL.md": "---\nname: Keeper\n---\n",
            },
        },
        "request": {"name": "deep"},
    },
    {
        "op": "delete",
        "label": "no roots configured: the built-in folder is searched and nothing is removed",
        "roots": [],
        "tree": TWO_ROOTS,
        "request": {"name": "ghost"},
    },
    {
        "op": "delete",
        "label": "a root folder that does not exist holds no skills",
        "roots": [("root0", True)],
        "tree": {"dirs": ["root0"], "files": {"root0/alpha/SKILL.md": SKILL_MD}},
        "request": {"name": "alpha", "root": "<base>/nowhere"},
    },
]


def plant(base: Path, tree: dict) -> None:
    for directory in tree.get("dirs", []):
        (base / directory).mkdir(parents=True, exist_ok=True)
    for name, content in tree.get("files", {}).items():
        path = base / name
        path.parent.mkdir(parents=True, exist_ok=True)
        # Bytes, not `write_text`: the text mode would turn every `\n` into `\r\n`
        # on Windows and the fixture's "after" would then describe a file the case
        # never meant to plant. The copy is byte-for-byte, so the seed decides.
        if isinstance(content, dict):
            path.write_bytes(bytes.fromhex(content["hex"]))
        else:
            path.write_bytes(content.encode("utf-8"))


def snapshot(base: Path) -> dict:
    """Every folder and file under `base`, POSIX-relative and in a fixed order."""
    dirs: list[str] = []
    files: dict[str, str] = {}
    for path in sorted(base.rglob("*")):
        relative = path.relative_to(base).as_posix()
        if path.is_dir():
            dirs.append(relative)
        elif path.is_file():
            files[relative] = path.read_bytes().hex()
    return {"dirs": dirs, "files": files}


def as_template(text: str, base: Path) -> str:
    """Put `<base>` back, so the answer does not carry this run's temporary folder."""
    return text.replace(str(base), "<base>")


def reason_of(status: int) -> str:
    return {400: "invalid", 404: "not-found", 409: "conflict"}.get(status, "store")


def body_of(response) -> dict:
    try:
        payload = response.json()
    except ValueError:
        return {"detail": response.text}
    return payload if isinstance(payload, dict) else {"detail": str(payload)}


def run_case(case: dict, client: TestClient) -> dict:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        directory = Path(directory)
        base = directory / "tree"
        base.mkdir()
        store = _SqliteTaskStore(directory / "tasks.db")
        state.monitor_store = store
        try:
            plant(base, case["tree"])
            if case["roots"]:
                saved = client.put(
                    "/api/admin/skills-roots",
                    json={
                        "roots": [
                            {"path": str(base / name), "is_default": is_default}
                            for name, is_default in case["roots"]
                        ]
                    },
                )
                if saved.status_code != 200:
                    raise SystemExit(f"could not save roots: {saved.text}")
            request = {
                key: value.replace("<base>", str(base))
                for key, value in case["request"].items()
            }
            if case["op"] == "import":
                response = client.post("/api/skills/import", json=request)
            else:
                response = client.delete(
                    "/api/skills/" + request["name"],
                    params={"root": request.get("root", "")},
                )
            entry = dict(case)
            entry["request"] = case["request"]
            expected = {"status": response.status_code}
            payload = body_of(response)
            if response.status_code == 200:
                expected["ok"] = True
                if "path" in payload:
                    payload["path"] = as_template(payload["path"], base)
                expected["value"] = payload
            else:
                expected["ok"] = False
                expected["reason"] = reason_of(response.status_code)
                expected["detail"] = payload.get("detail", "")
            entry["expected"] = expected
            entry["after"] = snapshot(base)
            return entry
        finally:
            store._conn.close()
            state.monitor_store = None


def generate() -> None:
    os.environ["SKILLS_ROOT"] = ""
    client = TestClient(main.app, raise_server_exceptions=False)
    cases = [run_case(case, client) for case in CASES]
    OUT.write_text(
        json.dumps({"cases": cases}, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )
    accepted = sum(1 for case in cases if case["expected"]["ok"])
    print(f"{len(cases)} cases ({accepted} accepted) -> {OUT}")


if __name__ == "__main__":
    generate()
