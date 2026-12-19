#!/usr/bin/env python3
"""Snapshot the two archive formats from the real Electron installation.

`archive-rs` is not a port of Python code: the source of truth is the byte
layout produced by Chromium's grit `data_pack.py` and by `@electron/asar`. The
only honest evidence available on this machine is the pair of archives the
running desktop shell actually ships:

    E:\\dev\\elo\\resources.pak
    E:\\dev\\elo\\resources\\app.asar

This generator parses both with an implementation written independently of the
Rust reader and writes `real_archives.json`. The Rust test
`installed_archives_match_the_generated_fixture` compares its own parse against
this snapshot when the files exist; on a machine without the installation the
test is a no-op and the synthetic builders in `tests/archive.rs` still cover the
layout.

The snapshot pins one installed build. Elo updates on this machine change
`app.asar` (counts, header size, file size) while the reader stays correct, so
the fixture records the build's identity (`app_name`, `app_version`, and the
file sizes). The Rust test compares field by field only when the installed
archive is that build; a different build is still parsed and its
`package.json` read, but the stale counts are not asserted (ADR-268).

Run from the original Python repository root:

    cd E:\\projects\\ngy-py-agent
    ./.venv/Scripts/python.exe rust/crates/archive-rs/fixtures/gen_archives.py
"""

import json
import struct
import sys
from pathlib import Path

PAK = Path(r"E:\dev\elo\resources.pak")
ASAR = Path(r"E:\dev\elo\resources\app.asar")
OUT = Path(__file__).resolve().parent / "real_archives.json"


def read_pak(path: Path) -> dict:
    data = path.read_bytes()
    version = struct.unpack_from("<I", data, 0)[0]
    if version == 4:
        count, encoding = struct.unpack_from("<IB", data, 4)
        aliases = 0
        header = 9
    elif version == 5:
        encoding, count, aliases = struct.unpack_from("<BxxxHH", data, 4)
        header = 12
    else:
        raise SystemExit(f"unsupported pak version {version}")

    entries = [
        struct.unpack_from("<HI", data, header + index * 6)
        for index in range(count + 1)
    ]
    data_offset = header + (count + 1) * 6 + aliases * 4
    if entries[0][1] != data_offset or entries[-1] != (0, len(data)):
        raise SystemExit("pak index does not close on the file size")
    gzip_count = sum(
        1
        for index in range(count)
        if entries[index + 1][1] - entries[index][1] >= 2
        and data[entries[index][1] : entries[index][1] + 2] == b"\x1f\x8b"
    )
    return {
        "version": version,
        "encoding": encoding,
        "resources": count,
        "aliases": aliases,
        "gzip": gzip_count,
        "first_id": entries[0][0],
        "last_id": entries[count - 1][0],
        "data_offset": data_offset,
        "file_size": len(data),
    }


def read_asar(path: Path) -> dict:
    size = path.stat().st_size
    with path.open("rb") as handle:
        head = handle.read(16)
        first, header_pickle, header_payload, json_len = struct.unpack("<IIII", head)
        if first != 4 or header_pickle != 4 + header_payload:
            raise SystemExit("asar Pickle lengths are not coherent")
        json_bytes = handle.read(json_len)
    header = json.loads(json_bytes)
    package = read_package_json(path, header, header_pickle)

    files = dirs = unpacked = 0

    def walk(node: dict) -> None:
        nonlocal files, dirs, unpacked
        for value in node["files"].values():
            if "files" in value:
                dirs += 1
                walk(value)
            elif "link" in value:
                continue
            else:
                files += 1
                if value.get("unpacked"):
                    unpacked += 1

    walk(header)
    return {
        "app_name": str(package.get("name", "")),
        "app_version": str(package.get("version", "")),
        "files": files,
        "dirs": dirs,
        "unpacked": unpacked,
        "data_offset": 8 + header_pickle,
        "file_size": size,
    }


def read_package_json(path: Path, header: dict, header_pickle: int) -> dict:
    node = header.get("files", {}).get("package.json")
    if not isinstance(node, dict) or "offset" not in node:
        raise SystemExit("app.asar has no package.json entry")
    with path.open("rb") as handle:
        handle.seek(8 + header_pickle + int(node["offset"]))
        payload = handle.read(int(node["size"]))
    package = json.loads(payload)
    if not isinstance(package, dict):
        raise SystemExit("app.asar package.json is not an object")
    return package


def main() -> int:
    missing = [str(path) for path in (PAK, ASAR) if not path.exists()]
    if missing:
        print("missing: " + ", ".join(missing))
        return 1
    snapshot = {
        "_why": "Parsed by gen_archives.py from the installed Electron shell; "
        "the Rust reader must agree with it.",
        "pak": read_pak(PAK),
        "asar": read_asar(ASAR),
    }
    OUT.write_text(json.dumps(snapshot, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {OUT}")
    print(json.dumps(snapshot, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
