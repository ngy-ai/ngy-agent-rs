"""Dump the skills page's answers, which are file-system scans rather than rows.

`GET /api/skills` is the first read in the port whose data does not live in SQLite.
It resolves four roots from a `settings` row and then walks each folder, so there are
two separate things to pin down:

* **The roots** — `Store::get_skills_roots()` in `dao/settings.py`: a JSON row, a
  legacy single-path row, and the ways a malformed row falls through to "never
  saved". That half is a database question and is recorded as settings rows, with
  the answer the real store returned for each.
* **The scan** — `agent/skills.py`: folder order, the three accepted file names,
  `---` frontmatter, and the fallbacks for a missing name or description. That half
  is a file-system question, so the fixture carries the **tree itself**: the file
  contents are recorded and the Rust test rebuilds the tree in a temporary folder
  before scanning it. Comparing against a live directory would make the test pass or
  fail depending on who runs it.

Two trees are recorded. `live` is the four roots this machine has configured, with
their real `SKILL.md` files. `synthetic` is a small tree built here to reach the
cases the live one does not happen to contain (a folder without `SKILL.md`, an
unterminated frontmatter block, a value in quotes, a mixed-case file name, a hidden
folder, a plain file beside the folders, an empty root, a missing root).

Paths travel as `<root0>`, `<root1>` … placeholders: a fixture is a file in the repo
and absolute paths from one machine mean nothing on another. The placeholder is the
prefix of every recorded path and file key, and the test substitutes it.

Run from the repository root:

    ./.venv/Scripts/python.exe rust/dao-rs/fixtures/gen_skills.py
"""

from __future__ import annotations

import importlib
import json
import shutil
import sys
import tempfile
from pathlib import Path

# Taken from the working directory, not from this file: the file lives under a
# junction (`<repo>/rust` -> the Rust repo), so resolving it walks out of the
# repository entirely.
ROOT = Path.cwd()
if not (ROOT / "dao").is_dir() or not (ROOT / "agent").is_dir():
    raise SystemExit(f"run this from the repository root; here: {ROOT}")
sys.path.insert(0, str(ROOT))

import dao.base  # noqa: E402
from dao.store import _SqliteTaskStore  # noqa: E402

skills_module = importlib.import_module("agent.skills")
config_module = importlib.import_module("agent.runtime.config")

SKILL_FILE_NAMES = ("SKILL.md", "skill.md", "Skill.md")


def skill_row(skill: dict[str, object]) -> dict[str, object]:
    """The four fields plus provenance: `root` is added by `list_skills_in_roots`."""
    return {
        "name": skill["name"],
        "display_name": skill["display_name"],
        "description": skill["description"],
        "path": skill["path"],
        "root": skill["root"],
    }


def root_row(root: dict[str, object]) -> dict[str, object]:
    return {"path": root["path"], "is_default": root["is_default"]}


def scan_tree(roots: list[dict[str, object]]) -> dict[str, object]:
    """Run the real scanner over `roots` and carry the files it could have read.

    Only the three candidate file names are recorded, because those are the only
    files `read_skill_metadata` looks at; a folder's scripts and assets cannot
    change the answer, and copying them would turn the fixture into a backup.
    """
    skills = skills_module.list_skills_in_roots(roots)
    files: dict[str, str] = {}
    for skill in skills:
        folder = Path(skill["path"])
        for filename in SKILL_FILE_NAMES:
            candidate = folder / filename
            if not candidate.is_file():
                continue
            # ``read_text`` in the source passes errors="replace", so a file that is
            # not UTF-8 still yields a name and description; latin-1 round-trips
            # every byte, which keeps the recorded text equal to what Python saw.
            files[str(candidate)] = candidate.read_text(encoding="utf-8", errors="replace")
            break
    return {"skills": [skill_row(skill) for skill in skills], "files": files}


def placeholder_tree(
    roots: list[str], tree: dict[str, object], dirs: list[str]
) -> dict[str, object]:
    """Rewrite absolute paths to `<rootN>` so the fixture is portable.

    `dirs` records the roots that exist but contribute no skill file — an empty root
    answers `[]` and a missing one answers `[]` too, so without it the test would
    not be able to tell "scanned an empty folder" from "scanned nothing".
    """
    def place(text: str) -> str:
        for index, root in enumerate(roots):
            if text == root:
                return f"<root{index}>"
            if text.startswith(root + "\\") or text.startswith(root + "/"):
                return f"<root{index}>" + text[len(root):]
        return text

    return {
        "roots": [f"<root{index}>" for index in range(len(roots))],
        "dirs": [place(path) for path in dirs],
        "skills": [
            {
                "name": skill["name"],
                "display_name": skill["display_name"],
                "description": skill["description"],
                "path": place(skill["path"]),
                "root": place(skill["root"]),
            }
            for skill in tree["skills"]
        ],
        "files": {place(path): text for path, text in tree["files"].items()},
    }


def build_synthetic(base: Path) -> list[str]:
    """A tree for the branches the live roots do not exercise."""
    roots = [base / "tree0", base / "tree1", base / "absent", base / "file_root"]
    tree0, tree1 = roots[0], roots[1]

    def write(relative: str, text: str) -> None:
        path = base / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")

    # Quoted frontmatter keys, one of them capitalised: `_split_frontmatter`
    # lower-cases the key and strips both quote characters.
    write(
        "tree0/Alpha/SKILL.md",
        '---\nName: "Alpha Skill"\ndescription: \'Does alpha things.\'\n---\n\nBody.\n',
    )
    # Lower-case file name; no description in the frontmatter, so the first body
    # line that is neither blank nor a heading becomes the description.
    write(
        "tree0/beta/skill.md",
        "---\nname: beta-runner\n---\n\n# Beta\n\nRuns beta jobs on demand.\n",
    )
    # Mixed-case file name and no frontmatter at all: the folder name is the
    # display name and the first non-heading line is the description.
    write(
        "tree0/Gamma/Skill.md",
        "\n\n# Gamma\n\nThird letter, no frontmatter.\n",
    )
    # Unterminated frontmatter: the source returns `({}, text)` — the whole
    # document, including the opening `---`, becomes the body. The first body line
    # is therefore "---", which is a description no reader would guess.
    write(
        "tree0/delta/SKILL.md",
        "---\nname: delta\ndescription: never closed\n\nbody line\n",
    )
    # Empty folder: no candidate file, so the folder name and an empty description.
    (tree0 / "epsilon").mkdir(parents=True, exist_ok=True)
    # Falsy values: `name:` and `description:` are present but empty, so both
    # fallbacks apply — the folder name, and the first body line.
    write(
        "tree0/zeta/SKILL.md",
        "---\nname:\ndescription:\n---\n\nz from the body\n",
    )
    # A plain file beside the folders is not a skill.
    write("tree0/eta.md", "not a skill\n")
    # Hidden folders are skipped before any file is read.
    write("tree0/.hidden/SKILL.md", "---\nname: hidden\n---\n\nshould not appear\n")

    write(
        "tree1/solo/SKILL.md",
        "---\nname: 单独技能\ndescription: 第二棵树里的中文描述。\n---\n\n正文。\n",
    )

    # A root that is a file rather than a folder answers [] like a missing one.
    roots[3].write_text("not a directory\n", encoding="utf-8")
    return [str(root) for root in roots]


SETTINGS_CASES: list[dict[str, object]] = [
    {"label": "json list", "settings": {"skills_roots": None}},
    {
        "label": "legacy single path",
        "settings": {"skills_root": "E:/legacy-skills"},
    },
    {"label": "legacy row blank", "settings": {"skills_root": "   "}},
    {"label": "no rows at all", "settings": {}},
    # `_get_json_setting` returns None for bad JSON, which sends the reader to the
    # legacy row — so a broken JSON row still resolves when that row exists.
    {"label": "broken json, no legacy", "settings": {"skills_roots": "{oops"}},
    {
        "label": "broken json, legacy present",
        "settings": {"skills_roots": "{oops", "skills_root": "E:/fallback"},
    },
    {"label": "json is an array", "settings": {"skills_roots": "[1, 2]"}},
    {"label": "roots is not a list", "settings": {"skills_roots": '{"roots": 5}'}},
    {
        "label": "entries skipped",
        "settings": {
            "skills_roots": json.dumps(
                {
                    "roots": [
                        7,
                        {"path": "   "},
                        {"path": None},
                        {"path": "  E:/a  ", "is_default": 1},
                        {"path": "E:/b"},
                    ]
                }
            )
        },
    },
    {
        "label": "duplicates kept as stored",
        "settings": {
            "skills_roots": json.dumps(
                {"roots": [{"path": "E:/a", "is_default": True}, {"path": "E:/a"}]}
            )
        },
    },
]

NORMALIZE_CASES: list[dict[str, object]] = [
    {
        "label": "blank and duplicate dropped, first marked default",
        "entries": [
            {"path": "", "is_default": True},
            {"path": "E:/skills", "is_default": False},
            {"path": "e:/SKILLS", "is_default": False},
            {"path": "E:/other", "is_default": False},
        ],
    },
    {
        "label": "no default marked, first becomes default",
        "entries": [{"path": "E:/a"}, {"path": "E:/b", "is_default": True}],
    },
    {
        "label": "two defaults, only the first kept",
        "entries": [
            {"path": "E:/a", "is_default": True},
            {"path": "E:/b", "is_default": True},
        ],
    },
    {
        "label": "trailing separators are the same folder",
        "entries": [{"path": "E:/a/"}, {"path": "E:\\a"}],
    },
]


def clear_settings(store: _SqliteTaskStore) -> None:
    """Give the next case a blank database.

    `_get_json_setting` answers None only when the row is *absent* (or unreadable),
    and the legacy fallback only runs in that None branch — so a case cannot be
    expressed by overwriting the previous case's rows. The store has no delete
    helper, so the connection is used directly.
    """
    store._conn.execute("DELETE FROM settings WHERE key IN ('skills_roots', 'skills_root')")
    store._conn.commit()


def main() -> int:
    source = ROOT / "monitor_tasks.db"
    if not source.exists():
        print(f"missing database: {source}", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory() as tmp:
        copy = Path(tmp) / "monitor_tasks.db"
        shutil.copyfile(source, copy)
        dao.base.TASK_DB_PATH = copy
        mcp_module = importlib.import_module("dao.mcp")
        store = _SqliteTaskStore(copy)
        state_module = importlib.import_module("commons.state")
        state_module.monitor_store = store
        try:
            live_roots = config_module.resolve_skills_roots()
            live_tree = scan_tree(live_roots)
            live = placeholder_tree(
                [root["path"] for root in live_roots],
                live_tree,
                [root["path"] for root in live_roots if Path(root["path"]).is_dir()],
            )
            # `roots` stays the placeholder list the tree is keyed on; the resolved
            # configuration goes beside it, spelling included.
            live["configured"] = [root_row(root) for root in live_roots]

            # Each settings case is a database of its own: the legacy fallback only
            # runs when the JSON row is absent or unreadable, so the rows have to be
            # written together and read back through the real store.
            # The production rows come first, before any case overwrites them: they are
            # what the page actually loads on this installation.
            production_rows = {
                key: store._get_setting(key) for key in ("skills_roots", "skills_root")
            }
            production_rows = {
                key: value for key, value in production_rows.items() if value is not None
            }
            cases: list[dict[str, object]] = []
            for case in SETTINGS_CASES:
                rows: dict[str, str] = {}
                for key, value in case["settings"].items():  # type: ignore[union-attr]
                    if key == "skills_roots" and value is None:
                        value = json.dumps(
                            {
                                "roots": [
                                    {"path": "E:/from-json", "is_default": True},
                                    {"path": "E:/second"},
                                ]
                            }
                        )
                    rows[key] = str(value)
                clear_settings(store)
                for key, value in rows.items():
                    store._set_setting(key, value)
                roots = store.get_skills_roots()
                cases.append(
                    {
                        "label": case["label"],
                        "settings": rows,
                        "expected": [root_row(root) for root in roots] if roots is not None else None,
                    }
                )
            # The rows this machine actually holds, back in place: this case is not a
            # contrived shape but the configuration the page reads on load.
            clear_settings(store)
            for key, value in production_rows.items():
                store._set_setting(key, value)
            roots = store.get_skills_roots()
            cases.append(
                {
                    "label": "production rows",
                    "settings": production_rows,
                    "expected": [root_row(root) for root in roots] if roots is not None else None,
                }
            )
            clear_settings(store)

            normalize: list[dict[str, object]] = []
            for case in NORMALIZE_CASES:
                entries = case["entries"]  # type: ignore[assignment]
                normalize.append(
                    {
                        "label": case["label"],
                        "entries": entries,
                        "expected": [root_row(root) for root in config_module.normalize_skills_roots(entries)],
                    }
                )
        finally:
            store.close()
            mcp_module.mcp_store.close()

        synthetic_roots = build_synthetic(Path(tmp) / "synthetic")
        synthetic_tree = scan_tree(
            [{"path": path, "is_default": index == 0} for index, path in enumerate(synthetic_roots)]
        )
        synthetic = placeholder_tree(
            synthetic_roots,
            synthetic_tree,
            [path for path in synthetic_roots if Path(path).is_dir()],
        )
        # The fourth root is a plain file, not a folder, and the scanner skips it; the
        # file itself is recorded so the rebuilt tree has the same shape.
        synthetic["files"][f"<root{len(synthetic_roots) - 1}>"] = "not a directory\n"

    payload = {
        "_source": (
            "agent.runtime.config.resolve_skills_roots / normalize_skills_roots + "
            "agent.skills.list_skills_in_roots + Store.get_skills_roots"
        ),
        "store_cases": cases,
        "normalize_cases": normalize,
        "live": live,
        "synthetic": synthetic,
    }
    here = Path(__file__).resolve().parent
    out = here / "skills.json"
    out.write_text(json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8")
    print(
        f"wrote {out.name}: {len(live['skills'])} live skills in {len(live['roots'])} roots, "
        f"{len(synthetic['skills'])} synthetic skills, "
        f"{len(cases)} settings cases, {len(normalize)} normalize cases"
    )
    for skill in live["skills"]:
        print(f"  {skill['name']:<40} {skill['display_name'][:40]}")
    for skill in synthetic["skills"]:
        print(f"  synth {skill['name']:<32} desc={skill['description'][:40]!r}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
