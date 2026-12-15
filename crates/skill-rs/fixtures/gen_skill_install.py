"""Record the three "add skill" sources through the real Python code.

The read half and the folder copy/delete half are pinned by `gen_skills.py` and
`gen_skills_write.py`. This file pins the three **install** surfaces the add-skill
dialog drives:

    POST /api/skills/install        a folder upload: an explicit file list
    POST /api/skills/upload         a ZIP archive uploaded as multipart
    POST /api/skills/import/github  a GitHub blob/tree URL fetched over HTTP

Every case is executed against the real FastAPI routes (`TestClient`) with a
temporary folder tree and database, and records the same things as the write
fixture: status, response (with `<base>` templated out), and the whole tree
afterwards (directories + every file's bytes in hex). The GitHub cases replace
only the network fetcher (`routes.agent_api.github_url_to_files` is wrapped
around the real `agent.skill_sources.github.github_url_to_files`, which takes an
injectable fetcher) so every URL parse, API walk, raw download, validation and
write step is the real implementation.

Run from the Python repository root:

    ./.venv/Scripts/python.exe rust/crates/skill-rs/fixtures/gen_skill_install.py
"""

from __future__ import annotations

import io
import json
import os
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

from fastapi.testclient import TestClient  # noqa: E402

import main  # noqa: E402
import routes.agent_api as agent_api  # noqa: E402
from agent.skill_sources import github as github_source  # noqa: E402
from commons import state  # noqa: E402
from dao import _SqliteTaskStore  # noqa: E402

OUT = Path(__file__).with_name("skills_install.json")

SKILL_MD = "---\nname: Fresh Skill\ndescription: fresh from disk\n---\nbody line\n"

BASE_TREE = {
    "dirs": ["root0", "root1"],
    "files": {"root0/keep/SKILL.md": "---\nname: Keep\n---\n"},
}


def make_zip(spec: dict) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        compression = (
            zipfile.ZIP_STORED if spec.get("stored") else zipfile.ZIP_DEFLATED
        )
        for item in spec["entries"]:
            info = zipfile.ZipInfo(item["name"])
            info.compress_type = compression
            data = item.get("content", "")
            if isinstance(data, dict):
                data = bytes.fromhex(data["hex"])
            elif isinstance(data, str):
                data = data.encode("utf-8")
            archive.writestr(info, data)
    return buffer.getvalue()


def build_cases() -> list[dict]:
    a_skill = [
        {"path": "SKILL.md", "content": SKILL_MD},
        {"path": "notes.md", "content": "a note\n"},
    ]
    cases: list[dict] = []

    def install(label: str, files: list[dict], name: str = "fresh", *, root: str = "", roots=None, tree=None):
        cases.append(
            {
                "op": "install",
                "label": label,
                "roots": roots if roots is not None else [("root0", True)],
                "tree": tree if tree is not None else BASE_TREE,
                "request": {"name": name, "files": files, "root": root},
            }
        )

    def install_lib(label: str, root: str, name: str, files: list[dict]):
        cases.append(
            {
                "op": "install_lib",
                "label": label,
                "roots": [],
                "tree": {"dirs": [], "files": {}},
                "request": {"root": root, "name": name, "files": files},
            }
        )

    def upload(label: str, zip_spec: dict | None, *, filename: str = "archive.zip", root: str = "", roots=None, tree=None, raw: str | None = None):
        entry = {
            "op": "upload",
            "label": label,
            "roots": roots if roots is not None else [("root0", True)],
            "tree": tree if tree is not None else BASE_TREE,
            "request": {"filename": filename, "root": root},
        }
        if raw is not None:
            entry["zip_hex"] = raw
        else:
            entry["zip_hex"] = make_zip(zip_spec).hex()
        cases.append(entry)

    # ---------------------------------------------------------------- install
    install("valid file list lands in the default root", a_skill)
    install("the default root is the second one", a_skill, roots=[("root0", False), ("root1", True)])
    install("explicit root overrides the default", a_skill, root="<base>/root1", roots=[("root0", True), ("root1", False)])
    install("explicit root spelled with a trailing separator", a_skill, root="<base>/root1/", roots=[("root0", True), ("root1", False)])
    install(
        "nested folders, empty file, CRLF and unicode survive",
        [
            {"path": "SKILL.md", "content": "---\nname: 中文技能\n---\n"},
            {"path": "docs/deep/guide.md", "content": "line1\r\nline2\r\n"},
            {"path": "docs/empty.txt", "content": ""},
        ],
        name="unicode-skill",
    )
    install("missing root folder is created (nested)", a_skill, root="<base>/root9/deeper")
    install("name is trimmed before validation", a_skill, name=" fresh ")
    install("name may hold dots, underscores and hyphens", a_skill, name="a.b_c-d")
    install("name of 64 chars is accepted", a_skill, name="a" * 64)
    install("name of 65 chars is rejected", a_skill, name="a" * 65)
    install("uppercase name is rejected", a_skill, name="MySkill")
    install("name starting with a hyphen is rejected", a_skill, name="-fresh")
    install("name with a dot segment is rejected", a_skill, name="..")
    install("name with a slash is rejected", a_skill, name="a/b")
    install("unicode name is rejected", a_skill, name="技能")
    install("missing SKILL.md is rejected", [{"path": "notes.md", "content": "x"}])
    install("a nested SKILL.md alone is rejected", [{"path": "docs/SKILL.md", "content": SKILL_MD}])
    install(
        "a nested SKILL.md next to a top-level one is rejected",
        [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "docs/SKILL.md", "content": SKILL_MD}],
    )
    install("duplicate path case-insensitively is rejected", [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "skill.md", "content": "x"}])
    install("path with a parent segment is rejected", [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "../evil.md", "content": "x"}])
    install("path with an inner dot segment is rejected", [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "a/../b.md", "content": "x"}])
    install("path with a dot segment is rejected", [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "./b.md", "content": "x"}])
    install("path with a trailing slash is rejected", [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "dir/", "content": "x"}])
    install("path with a leading slash is rejected", [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "/abs.md", "content": "x"}])
    install("path with a backslash is rejected", [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "a\\b.md", "content": "x"}])
    install("path with surrounding spaces is rejected", [{"path": "SKILL.md", "content": SKILL_MD}, {"path": " b.md", "content": "x"}])
    install("path with empty segment is rejected", [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "a//b.md", "content": "x"}])
    install("existing skill folder is a conflict", a_skill, tree={"dirs": ["root0/fresh"], "files": {"root0/fresh/SKILL.md": "old\n"}})
    install("existing skill file is a conflict", a_skill, tree={"dirs": ["root0"], "files": {"root0/fresh": "plain file\n"}})
    install("root occupied by a file is a conflict", a_skill, tree={"dirs": [], "files": {"afile": "x\n"}}, root="<base>/afile")
    install(
        "a write failure removes the half-written skill",
        [
            {"path": "SKILL.md", "content": SKILL_MD},
            {"path": "a", "content": "x"},
            {"path": "a/b.md", "content": "y"},
        ],
    )
    install(
        "128 files are accepted",
        [{"path": "SKILL.md", "content": SKILL_MD}] + [{"path": f"f{i}.md", "content": "x"} for i in range(127)],
    )
    install(
        "129 files are rejected",
        [{"path": "SKILL.md", "content": SKILL_MD}] + [{"path": f"f{i}.md", "content": "x"} for i in range(128)],
    )
    install_lib("library rejects a blank root", "", "fresh", a_skill)
    install_lib("library rejects an empty file list", "root0", "fresh", [])
    install_lib(
        "library rejects a blank file path",
        "root0",
        "fresh",
        [{"path": "SKILL.md", "content": SKILL_MD}, {"path": "", "content": "x"}],
    )

    # ----------------------------------------------------------------- upload
    upload(
        "zip with one top folder strips it and takes the folder name",
        {"entries": [{"name": "demo/SKILL.md", "content": SKILL_MD}, {"name": "demo/docs/a.md", "content": "a\n"}]},
        filename="other-name.zip",
    )
    upload(
        "flat zip takes the fallback name from the file name",
        {"entries": [{"name": "SKILL.md", "content": SKILL_MD}], "stored": True},
        filename="flat-skill.zip",
    )
    upload(
        "zip directory entries are skipped",
        {"entries": [{"name": "demo/", "content": ""}, {"name": "demo/SKILL.md", "content": SKILL_MD}]},
    )
    upload(
        "zip archive noise is skipped",
        {
            "entries": [
                {"name": "__MACOSX/demo/._SKILL.md", "content": "junk"},
                {"name": "demo/.DS_Store", "content": "junk"},
                {"name": "demo/Thumbs.db", "content": "junk"},
                {"name": "demo/SKILL.md", "content": SKILL_MD},
            ]
        },
    )
    upload(
        "zip holding only noise has no files",
        {"entries": [{"name": "__MACOSX/a.txt", "content": "x"}, {"name": "Thumbs.db", "content": "x"}]},
    )
    upload("zip holding only directories has no files", {"entries": [{"name": "demo/", "content": ""}]})
    upload("zip with two top folders has no top-level SKILL.md", {"entries": [{"name": "a/SKILL.md", "content": SKILL_MD}, {"name": "b/notes.md", "content": "x"}]})
    upload("zip without SKILL.md is rejected", {"entries": [{"name": "demo/notes.md", "content": "x"}]})
    upload("zip with a nested SKILL.md only is rejected", {"entries": [{"name": "demo/docs/SKILL.md", "content": SKILL_MD}]})
    upload(
        "zip entry with a backslash keeps the backslash as a separator",
        {"entries": [{"name": "demo\\SKILL.md", "content": SKILL_MD}]},
    )
    upload(
        "zip entry with a dot top folder derives an invalid skill name",
        {"entries": [{"name": "./SKILL.md", "content": SKILL_MD}]},
    )
    upload(
        "zip entry with a parent segment after stripping is rejected",
        {"entries": [{"name": "a/../SKILL.md", "content": SKILL_MD}, {"name": "a/notes.md", "content": "x"}]},
    )
    upload("zip entry with a leading slash is rejected", {"entries": [{"name": "/SKILL.md", "content": SKILL_MD}]})
    upload(
        "zip with a non-UTF-8 file is rejected",
        {"entries": [{"name": "demo/SKILL.md", "content": SKILL_MD}, {"name": "demo/notes.md", "content": {"hex": "fffe"}}]},
    )
    upload(
        "zip with an invalid skill name is rejected",
        {"entries": [{"name": "Demo/SKILL.md", "content": SKILL_MD}]},
    )
    upload(
        "zip over an existing skill is a conflict",
        {"entries": [{"name": "keep/SKILL.md", "content": SKILL_MD}]},
    )
    upload(
        "zip installs into an explicit root",
        {"entries": [{"name": "demo/SKILL.md", "content": SKILL_MD}]},
        root="<base>/root1",
        roots=[("root0", True), ("root1", False)],
    )
    upload("corrupt zip bytes are rejected", None, raw=b"not a zip".hex())

    # ---------------------------------------------------------------- github
    def github(
        label: str,
        url: str,
        *,
        name: str = "",
        ref: str = "",
        subdirectory: str = "",
        root: str = "",
        roots=None,
        responses=None,
        tree=None,
        raise_error: str = "",
    ):
        cases.append(
            {
                "op": "github",
                "label": label,
                "roots": roots if roots is not None else [("root0", True)],
                "tree": tree if tree is not None else BASE_TREE,
                "request": {
                    "url": url,
                    "name": name,
                    "ref": ref,
                    "subdirectory": subdirectory,
                    "root": root,
                    "responses": responses or {},
                    "raise": raise_error,
                },
            }
        )

    raw_blob = "https://raw.githubusercontent.com/owner/repo/main/skills/demo/SKILL.md"
    github(
        "raw URL of a SKILL.md becomes one file named after its folder",
        raw_blob,
        responses={raw_blob: [200, SKILL_MD]},
    )
    github(
        "raw URL at the repo root falls back to the repo name",
        "https://raw.githubusercontent.com/owner/repo/main/SKILL.md",
        responses={"https://raw.githubusercontent.com/owner/repo/main/SKILL.md": [200, SKILL_MD]},
    )
    blob_url = "https://github.com/owner/repo/blob/v2/skills/demo/SKILL.md"
    github(
        "blob URL fetches the raw file at its ref",
        blob_url,
        responses={"https://raw.githubusercontent.com/owner/repo/v2/skills/demo/SKILL.md": [200, SKILL_MD]},
    )
    github(
        "blob URL with an explicit name",
        blob_url,
        name="Custom",
        responses={"https://raw.githubusercontent.com/owner/repo/v2/skills/demo/SKILL.md": [200, SKILL_MD]},
    )
    github(
        "blob URL not pointing at a SKILL.md is rejected",
        "https://github.com/owner/repo/blob/main/README.md",
        responses={},
    )
    github("raw URL with too few segments is rejected", "https://raw.githubusercontent.com/owner/repo", responses={})
    repo_tree = {
        "sha": "abc",
        "tree": [
            {"path": "skills/demo/SKILL.md", "type": "blob"},
            {"path": "skills/demo/docs/a.md", "type": "blob"},
            {"path": "skills/demo", "type": "tree"},
        ],
        "truncated": False,
    }
    tree_url = "https://github.com/owner/repo/tree/main/skills/demo"
    github(
        "tree URL walks the API tree and downloads the skill root",
        tree_url,
        responses={
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, json.dumps(repo_tree)],
            "https://raw.githubusercontent.com/owner/repo/main/skills/demo/SKILL.md": [200, SKILL_MD],
            "https://raw.githubusercontent.com/owner/repo/main/skills/demo/docs/a.md": [200, "a\n"],
        },
    )
    github(
        "tree URL with an explicit name",
        tree_url,
        name="chosen-name",
        responses={
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, json.dumps(repo_tree)],
            "https://raw.githubusercontent.com/owner/repo/main/skills/demo/SKILL.md": [200, SKILL_MD],
            "https://raw.githubusercontent.com/owner/repo/main/skills/demo/docs/a.md": [200, "a\n"],
        },
    )
    bare_meta = "https://api.github.com/repos/owner/repo"
    bare_tree = "https://api.github.com/repos/owner/repo/git/trees/trunk?recursive=1"
    bare_blobs = {
        "tree": [
            {"path": "pack/my-skill/SKILL.md", "type": "blob"},
            {"path": "pack/my-skill/notes.md", "type": "blob"},
        ]
    }
    github(
        "bare repo URL resolves the default branch first",
        "https://github.com/owner/repo.git",
        responses={
            bare_meta: [200, json.dumps({"default_branch": "trunk"})],
            bare_tree: [200, json.dumps(bare_blobs)],
            "https://raw.githubusercontent.com/owner/repo/trunk/pack/my-skill/SKILL.md": [200, SKILL_MD],
            "https://raw.githubusercontent.com/owner/repo/trunk/pack/my-skill/notes.md": [200, "n\n"],
        },
    )
    bare_meta_main = "https://api.github.com/repos/owner/repo"
    github(
        "bare repo URL with no default_branch falls back to main",
        "https://github.com/owner/repo",
        responses={
            bare_meta_main: [200, json.dumps({})],
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, json.dumps(bare_blobs)],
            "https://raw.githubusercontent.com/owner/repo/main/pack/my-skill/SKILL.md": [200, SKILL_MD],
            "https://raw.githubusercontent.com/owner/repo/main/pack/my-skill/notes.md": [200, "n\n"],
        },
    )
    github(
        "bare repo URL with explicit ref and subdirectory",
        "https://github.com/owner/repo",
        ref="dev",
        subdirectory="pack/my-skill",
        responses={
            "https://api.github.com/repos/owner/repo/git/trees/dev?recursive=1": [200, json.dumps({"tree": [{"path": "pack/my-skill/SKILL.md", "type": "blob"}]})],
            "https://raw.githubusercontent.com/owner/repo/dev/pack/my-skill/SKILL.md": [200, SKILL_MD],
        },
    )
    flat_tree = {"tree": [{"path": "SKILL.md", "type": "blob"}, {"path": "docs/a.md", "type": "blob"}]}
    github(
        "flat repository root becomes a skill named after the repo",
        "https://github.com/owner/repo/tree/main",
        responses={
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, json.dumps(flat_tree)],
            "https://raw.githubusercontent.com/owner/repo/main/SKILL.md": [200, SKILL_MD],
            "https://raw.githubusercontent.com/owner/repo/main/docs/a.md": [200, "a\n"],
        },
    )
    github(
        "tree directory holding no files is rejected",
        "https://github.com/owner/repo/tree/main/empty",
        responses={
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, json.dumps(repo_tree)],
        },
    )
    two_skills = {
        "tree": [
            {"path": "a/SKILL.md", "type": "blob"},
            {"path": "b/SKILL.md", "type": "blob"},
        ]
    }
    github(
        "tree with two candidate skill folders is rejected",
        "https://github.com/owner/repo",
        responses={
            bare_meta: [200, json.dumps({"default_branch": "main"})],
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, json.dumps(two_skills)],
        },
    )
    github(
        "tree with a nested SKILL.md next to a root one is rejected",
        "https://github.com/owner/repo/tree/main/skill",
        responses={
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, json.dumps({"tree": [{"path": "skill/SKILL.md", "type": "blob"}, {"path": "skill/docs/SKILL.md", "type": "blob"}]})],
        },
    )
    github(
        "raw file download 404 is reported",
        raw_blob,
        responses={raw_blob: [404, "not found"]},
    )
    github(
        "raw file download 403 is reported as a rate limit",
        raw_blob,
        responses={raw_blob: [403, "rate limited"]},
    )
    github(
        "raw file download 429 is reported as a rate limit",
        raw_blob,
        responses={raw_blob: [429, "rate limited"]},
    )
    github(
        "raw file download 500 is reported with its status",
        raw_blob,
        responses={raw_blob: [500, "boom"]},
    )
    github(
        "raw file that is not UTF-8 is rejected",
        raw_blob,
        responses={raw_blob: [200, {"hex": "fffe"}]},
    )
    github(
        "metadata 404 is reported",
        "https://github.com/owner/repo",
        responses={bare_meta: [404, "missing"]},
    )
    github(
        "unreadable metadata JSON is rejected",
        "https://github.com/owner/repo",
        responses={bare_meta: [200, "not json"]},
    )
    github(
        "unreadable tree JSON is rejected",
        tree_url,
        responses={"https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, "not json"]},
    )
    github(
        "tree API 403 is reported as a rate limit",
        tree_url,
        responses={"https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [403, "rate limited"]},
    )
    github(
        "a failing fetch surfaces as a server error",
        raw_blob,
        raise_error="network down",
    )
    github(
        "file download inside a tree failing is reported",
        tree_url,
        responses={
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, json.dumps(repo_tree)],
            "https://raw.githubusercontent.com/owner/repo/main/skills/demo/SKILL.md": [404, "missing"],
        },
    )
    github("URL without a scheme is rejected", "github.com/owner/repo", responses={})
    github("URL with another host is rejected", "https://gitlab.com/owner/repo", responses={})
    github("empty URL is rejected", "   ", responses={})
    github("raw URL with ftp scheme is rejected", "ftp://raw.githubusercontent.com/o/r/main/SKILL.md", responses={})
    github("github URL with one segment is rejected", "https://github.com/owner", responses={})
    github("blob URL without a file path is rejected", "https://github.com/owner/repo/blob/main", responses={})
    github(
        "unsupported github page kind is rejected",
        "https://github.com/owner/repo/issues/1",
        responses={},
    )
    github(
        "github host case is ignored",
        "https://GitHub.com/owner/repo/blob/main/skills/demo/SKILL.md",
        responses={"https://raw.githubusercontent.com/owner/repo/main/skills/demo/SKILL.md": [200, SKILL_MD]},
    )
    github(
        "tree with an explicit root installs there",
        tree_url,
        root="<base>/root1",
        roots=[("root0", True), ("root1", False)],
        responses={
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1": [200, json.dumps(repo_tree)],
            "https://raw.githubusercontent.com/owner/repo/main/skills/demo/SKILL.md": [200, SKILL_MD],
            "https://raw.githubusercontent.com/owner/repo/main/skills/demo/docs/a.md": [200, "a\n"],
        },
    )
    github(
        "github skill that already exists is a conflict",
        raw_blob,
        tree={"dirs": ["root0/demo"], "files": {"root0/demo/SKILL.md": "old\n"}},
        responses={raw_blob: [200, SKILL_MD]},
    )
    return cases


def plant(base: Path, tree: dict) -> None:
    for directory in tree.get("dirs", []):
        (base / directory).mkdir(parents=True, exist_ok=True)
    for name, content in tree.get("files", {}).items():
        path = base / name
        path.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(content, dict):
            path.write_bytes(bytes.fromhex(content["hex"]))
        else:
            path.write_bytes(content.encode("utf-8"))


def snapshot(base: Path) -> dict:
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
    return text.replace(str(base), "<base>")


def reason_of(status: int) -> str:
    return {400: "invalid", 404: "not-found", 409: "conflict"}.get(status, "store")


def body_of(response) -> dict:
    try:
        payload = response.json()
    except ValueError:
        return {"detail": response.text}
    return payload if isinstance(payload, dict) else {"detail": str(payload)}


def substitute(value, base: Path):
    if isinstance(value, str):
        return value.replace("<base>", str(base))
    return value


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
            entry = dict(case)
            expected: dict = {}
            if case["op"] == "install_lib":
                from agent.skill_sources.files import SkillSourceError, install_skill_files

                try:
                    result = install_skill_files(
                        substitute(case["request"]["root"], base),
                        case["request"]["name"],
                        case["request"]["files"],
                    )
                    result["path"] = as_template(str(result["path"]), base)
                    expected = {"status": 200, "ok": True, "value": result}
                except SkillSourceError as exc:
                    expected = {"status": 400, "ok": False, "reason": "invalid", "detail": str(exc)}
                except OSError as exc:
                    expected = {"status": 500, "ok": False, "reason": "store", "detail": str(exc)}
            elif case["op"] == "install":
                payload = {
                    "name": case["request"]["name"],
                    "files": case["request"]["files"],
                    "root": substitute(case["request"]["root"], base),
                }
                response = client.post("/api/skills/install", json=payload)
                expected = response_expected(response, base)
            elif case["op"] == "upload":
                data = bytes.fromhex(case["zip_hex"])
                response = client.post(
                    "/api/skills/upload",
                    params={"root": substitute(case["request"]["root"], base)},
                    files={"file": (case["request"]["filename"], data, "application/zip")},
                )
                expected = response_expected(response, base)
            elif case["op"] == "github":
                request = case["request"]
                requests: list[str] = []

                def fake_fetch(url: str):
                    requests.append(url)
                    if request.get("raise"):
                        raise RuntimeError(request["raise"])
                    status, body = request["responses"].get(url, [404, ""])
                    if isinstance(body, dict):
                        return status, bytes.fromhex(body["hex"])
                    return status, body.encode("utf-8")

                original = agent_api.github_url_to_files

                def wrapped(url, name="", ref="", subdirectory=""):
                    return github_source.github_url_to_files(
                        url, name=name, ref=ref, subdirectory=subdirectory, fetcher=fake_fetch
                    )

                agent_api.github_url_to_files = wrapped
                try:
                    response = client.post(
                        "/api/skills/import/github",
                        json={
                            "url": request["url"],
                            "name": request["name"],
                            "ref": request["ref"],
                            "subdirectory": request["subdirectory"],
                            "root": substitute(request["root"], base),
                        },
                    )
                finally:
                    agent_api.github_url_to_files = original
                entry["requests"] = requests
                expected = response_expected(response, base)
            else:
                raise SystemExit(f"unknown op: {case['op']}")
            entry["expected"] = expected
            entry["after"] = snapshot(base)
            return entry
        finally:
            store._conn.close()
            state.monitor_store = None


def response_expected(response, base: Path) -> dict:
    expected: dict = {"status": response.status_code}
    payload = body_of(response)
    if response.status_code == 200:
        expected["ok"] = True
        if "path" in payload:
            payload["path"] = as_template(str(payload["path"]), base)
        expected["value"] = payload
    else:
        expected["ok"] = False
        expected["reason"] = reason_of(response.status_code)
        expected["detail"] = payload.get("detail", "")
    return expected


def generate() -> None:
    os.environ["SKILLS_ROOT"] = ""
    client = TestClient(main.app, raise_server_exceptions=False)
    cases = [run_case(case, client) for case in build_cases()]
    OUT.write_text(
        json.dumps({"cases": cases}, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )
    accepted = sum(1 for case in cases if case["expected"]["ok"])
    print(f"{len(cases)} cases ({accepted} accepted) -> {OUT}")


if __name__ == "__main__":
    generate()
