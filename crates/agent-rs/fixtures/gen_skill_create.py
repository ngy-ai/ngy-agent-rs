"""Capture ``skill_create`` calls from the real Python implementation.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_skill_create.py

Every expected text, details object and written file comes from calling
`agent.tools.skill_create.make_skill_create_tool` against a real temporary
library folder. The temporary root is replaced by `<root>` so the fixture is
portable; the Rust replay substitutes its own temp root and compares the same
sentences and bytes.
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
from pathlib import Path
from typing import Any, Dict, List, Optional

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools.skill_create import (  # noqa: E402
    SKILL_CREATE_DESCRIPTION,
    SKILL_CREATE_PARAMETERS,
    make_skill_create_tool,
)

SKILL_MD = "---\nname: Demo Skill\ndescription: a demo skill\n---\nbody\n"


def files(*pairs: tuple[str, str]) -> List[Dict[str, str]]:
    return [{"path": path, "content": text} for path, text in pairs]


def snapshot(root: Path) -> Dict[str, str]:
    """Every file under the temp library, keyed by POSIX relative path."""
    found: Dict[str, str] = {}
    if not root.exists():
        return found
    for path in sorted(root.rglob("*")):
        if path.is_file():
            found[path.relative_to(root).as_posix()] = path.read_text(encoding="utf-8")
    return found


def case(
    name: str,
    calls: List[Dict[str, Any]],
    *,
    skills_root: Optional[str] = "<temp>",
    preinstall: Optional[List[Dict[str, Any]]] = None,
) -> Dict[str, Any]:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        tool_root = None if skills_root is None else str(root)
        tool = make_skill_create_tool(tool_root)
        if preinstall:
            for call in preinstall:
                tool(**call)
        outputs = []
        for arguments in calls:
            outcome = tool(**arguments)
            text = outcome.model_text.replace(str(root), "<root>")
            escaped_root = json.dumps(str(root))[1:-1]
            details = json.loads(
                json.dumps(outcome.details, ensure_ascii=False).replace(
                    escaped_root, "<root>"
                )
            )
            outputs.append({"arguments": arguments, "model_text": text, "details": details})
        return {
            "name": name,
            "skills_root": skills_root,
            "calls": outputs,
            "tree": snapshot(root),
        }


def cases() -> List[Dict[str, Any]]:
    return [
        case(
            "valid_install",
            [
                {
                    "name": "weekly-report",
                    "files": files(
                        ("SKILL.md", SKILL_MD),
                        ("docs/guide.md", "# guide\n"),
                        ("data/notes.txt", "note\n"),
                    ),
                }
            ],
        ),
        case(
            "name_is_trimmed",
            [{"name": "  demo  ", "files": files(("SKILL.md", SKILL_MD))}],
        ),
        case(
            "missing_skill_md",
            [{"name": "demo", "files": files(("readme.md", "hi"))}],
        ),
        case(
            "existing_skill_is_not_overwritten",
            [
                {"name": "demo", "files": files(("SKILL.md", SKILL_MD))},
                {
                    "name": "demo",
                    "files": files(("SKILL.md", "---\nname: Other\n---\n")),
                },
            ],
        ),
        case(
            "nested_skill_md",
            [
                {
                    "name": "demo",
                    "files": files(
                        ("SKILL.md", SKILL_MD),
                        ("inner/SKILL.md", SKILL_MD),
                    ),
                }
            ],
        ),
        case(
            "bad_name_uppercase",
            [{"name": "Demo", "files": files(("SKILL.md", SKILL_MD))}],
        ),
        case(
            "bad_name_too_long",
            [{"name": "x" * 65, "files": files(("SKILL.md", SKILL_MD))}],
        ),
        case(
            "path_traversal",
            [
                {
                    "name": "demo",
                    "files": files(("SKILL.md", SKILL_MD), ("../escape.md", "x")),
                }
            ],
        ),
        case(
            "duplicate_path_case_insensitive",
            [
                {
                    "name": "demo",
                    "files": files(
                        ("SKILL.md", SKILL_MD),
                        ("README.md", "one"),
                        ("readme.md", "two"),
                    ),
                }
            ],
        ),
        case(
            "non_text_content",
            [{"name": "demo", "files": [{"path": "SKILL.md", "content": 5}]}],
        ),
        case(
            "missing_path_field",
            [{"name": "demo", "files": [{"content": "x"}]}],
        ),
        case("empty_files", [{"name": "demo", "files": []}]),
        case(
            "unbound_library",
            [{"name": "demo", "files": files(("SKILL.md", SKILL_MD))}],
            skills_root=None,
        ),
    ]


def main() -> None:
    data = {
        "_source": "agent/tools/skill_create/*.py",
        "description": SKILL_CREATE_DESCRIPTION,
        "parameters": SKILL_CREATE_PARAMETERS,
        "cases": cases(),
    }
    output = HERE / "skill_create.json"
    output.write_text(
        json.dumps(data, ensure_ascii=False, indent=1) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"wrote {output.name} {output.stat().st_size} bytes")


if __name__ == "__main__":
    main()
