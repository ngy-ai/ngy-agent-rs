"""Generate `fixtures/codec_hashes.json`: CPython encode-map snapshots.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_codec_hashes.py

Why a hash instead of a table: the Rust encoders reverse the CPython decode
tables (`charset-normalizer-core`) plus the overrides in `overrides/`. To
prove the whole mapping (every Unicode scalar, duplicates included) equals
CPython's `chr(cp).encode(codec)`, the fixture stores a SHA-256 over the sorted
`(character, length, bytes)` rows as big-endian `(u32, u32)` + raw bytes. The
ISO-2022 planes are hashed the same way from CPython's single-character
encodes.
"""

from __future__ import annotations

import hashlib
import json
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "codec_hashes.json"

STATELESS = [
    "cp037", "cp1006", "cp1026", "cp1125", "cp1140", "cp1250", "cp1251", "cp1253",
    "cp1254", "cp1255", "cp1256", "cp1257", "cp1258", "cp273", "cp424", "cp437",
    "cp500", "cp720", "cp737", "cp775", "cp850", "cp852", "cp855", "cp856",
    "cp857", "cp858", "cp860", "cp861", "cp862", "cp863", "cp864", "cp865",
    "cp866", "cp869", "cp874", "cp875", "hp_roman8", "iso8859_2", "iso8859_3",
    "iso8859_4", "iso8859_5", "iso8859_6", "iso8859_7", "iso8859_8", "iso8859_9",
    "iso8859_10", "iso8859_11", "iso8859_13", "iso8859_14", "iso8859_15",
    "iso8859_16", "koi8_r", "koi8_t", "koi8_u", "kz1048", "mac_cyrillic",
    "mac_greek", "mac_iceland", "mac_latin2", "mac_roman", "mac_turkish",
    "ptcp154", "tis_620", "big5", "big5hkscs", "cp932", "cp949", "cp950",
    "euc_kr", "gb2312", "gbk", "gb18030", "shift_jis", "johab", "euc_jp",
    "euc_jis_2004", "euc_jisx0213", "shift_jis_2004", "shift_jisx0213",
    "mac_arabic", "mac_croatian", "mac_farsi", "mac_romanian", "palmos",
]


def digest(rows) -> str:
    hasher = hashlib.sha256()
    for character, raw in sorted(rows):
        hasher.update(struct.pack(">II", character, len(raw)))
        hasher.update(raw)
    return hasher.hexdigest()


def digest_outcomes(rows) -> str:
    """Hash `(cp, bytes | None)` rows, keeping failures in the hash."""
    hasher = hashlib.sha256()
    for cp, raw in rows:
        hasher.update(struct.pack(">III", cp, 0 if raw is None else 1, 0 if raw is None else len(raw)))
        if raw is not None:
            hasher.update(raw)
    return hasher.hexdigest()


def encode_map(codec: str):
    result = {}
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        ch = chr(cp)
        try:
            result[cp] = ch.encode(codec)
        except UnicodeEncodeError:
            pass
    return result


def stateless_hashes():
    tables = {}
    quads = {}
    for codec in STATELESS:
        enc = encode_map(codec)
        if codec == "gb18030":
            two = [(cp, raw) for cp, raw in enc.items() if len(raw) <= 2]
            four = [(cp, raw) for cp, raw in enc.items() if len(raw) == 4]
            tables[codec] = digest(two)
            quads[codec] = digest(four)
        else:
            tables[codec] = digest((cp, raw) for cp, raw in enc.items())
    return tables, quads


def single_char(codec: str, cp: int):
    try:
        return chr(cp).encode(codec)
    except UnicodeEncodeError:
        return None


def plane_rows(codec: str, prefix: bytes, suffix: bytes = b"\x1b(B", one_byte: bool = False):
    rows = []
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        raw = single_char(codec, cp)
        if raw is None or not raw.startswith(prefix) or not raw.endswith(suffix):
            continue
        body = raw[len(prefix) : len(raw) - len(suffix)] if suffix else raw[len(prefix) :]
        if len(body) != (1 if one_byte else 2):
            continue
        rows.append((cp, body))
    return rows


def kr_rows():
    rows = []
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        raw = single_char("iso2022_kr", cp)
        if raw is None:
            continue
        prefix = b"\x1b$)C\x0e"
        if raw.startswith(prefix) and raw.endswith(b"\x0f") and len(raw) == len(prefix) + 3:
            rows.append((cp, raw[len(prefix) : -1]))
    return rows


def plane_hashes():
    return {
        "jis0208": digest(plane_rows("iso2022_jp", b"\x1b$B")),
        "jis0212": digest(plane_rows("iso2022_jp_1", b"\x1b$(D")),
        "ksc": digest(kr_rows()),
        "gb": digest(plane_rows("iso2022_jp_2", b"\x1b$(A")),
        "plane1_2004": digest(plane_rows("iso2022_jp_2004", b"\x1b$(Q")),
        "plane1_2000": digest(plane_rows("iso2022_jp_3", b"\x1b$(O")),
        "plane2": digest(plane_rows("iso2022_jp_2004", b"\x1b$(P")),
        "plane2_2000": digest(plane_rows("iso2022_jp_3", b"\x1b$(P")),
        "kata": digest(plane_rows("iso2022_jp_ext", b"\x1b(I", suffix=b"\x1b(B", one_byte=True)),
    }


def encode_outcomes(codec: str):
    rows = []
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        try:
            raw = chr(cp).encode(codec)
        except Exception:  # noqa: BLE001 - plain UnicodeError included
            raw = None
        rows.append((cp, raw))
    return rows


def special_hashes():
    from unicodedata import ucd_3_2_0 as u
    from encodings import idna as idna_codec
    import stringprep

    def nameprep(ch):
        try:
            return idna_codec.nameprep(ch).encode("utf-8")
        except Exception:  # noqa: BLE001
            return None

    nfkc_rows = []
    nameprep_rows = []
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        ch = chr(cp)
        nfkc_rows.append((cp, u.normalize("NFKC", ch).encode("utf-8")))
        nameprep_rows.append((cp, nameprep(ch)))
    return {
        "unicode_escape": digest_outcomes(encode_outcomes("unicode_escape")),
        "raw_unicode_escape": digest_outcomes(encode_outcomes("raw_unicode_escape")),
        "punycode": digest_outcomes(encode_outcomes("punycode")),
        "idna": digest_outcomes(encode_outcomes("idna")),
        "idna_nfkc": digest_outcomes(nfkc_rows),
        "idna_nameprep": digest_outcomes(nameprep_rows),
    }


def codepage_hashes():
    import ctypes

    kernel32 = ctypes.windll.kernel32
    acp = int(kernel32.GetACP())
    oemcp = int(kernel32.GetOEMCP())

    def decode_outcomes(codec: str):
        rows = []
        for first in range(256):
            for second in range(256):
                raw = bytes([first, second])
                try:
                    text = raw.decode(codec)
                except UnicodeDecodeError:
                    text = None
                rows.append((first * 256 + second, None if text is None else text.encode("utf-8")))
        return digest_outcomes(rows)

    return {
        "acp": acp,
        "oemcp": oemcp,
        "mbcs": digest_outcomes(encode_outcomes("mbcs")),
        "oem": digest_outcomes(encode_outcomes("oem")),
        "decode_mbcs": decode_outcomes("mbcs"),
        "decode_oem": decode_outcomes("oem"),
    }


def decode_table_hashes():
    tables = {}
    for codec in ["mac_arabic", "mac_croatian", "mac_farsi", "mac_romanian", "palmos"]:
        rows = []
        for byte in range(256):
            text = bytes([byte]).decode(codec)
            rows.append((byte, text.encode("utf-8")))
        tables[codec] = digest(rows)
    return tables


def main():
    tables, quads = stateless_hashes()
    payload = {
        "_source": "CPython 3.12 chr(cp).encode(codec) over all code points; SHA-256 over big-endian (u32, u32) rows",
        "encode_tables": tables,
        "gb18030_quads": quads["gb18030"],
        "planes": plane_hashes(),
        "special": special_hashes(),
        "codepages": codepage_hashes(),
        "decode_tables": decode_table_hashes(),
    }
    OUT.write_text(json.dumps(payload, indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    print("wrote", OUT)


if __name__ == "__main__":
    main()
