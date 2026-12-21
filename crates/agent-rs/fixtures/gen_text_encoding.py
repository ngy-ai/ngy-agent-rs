"""Capture `agent/tools/text_encoding.py` and `exec_command.decode_capture`.

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_text_encoding.py

Why the real module: every error sentence, detail key order, byte offset,
canonical codec name and suggestion ranking is the source's behavior. The
source venv has `charset-normalizer` installed, so the fixture pins that real
detector path (BOM + top three ranked candidates + trial decodes).
"""

from __future__ import annotations

import base64
import codecs
import json
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
PYROOT = Path(r"E:\projects\ngy-py-agent")
sys.path.insert(0, str(PYROOT))
os.chdir(PYROOT)

from agent.tools import text_encoding as te  # noqa: E402
from agent.tools.exec_command import containment  # noqa: E402


def b64(raw: bytes) -> str:
    return base64.b64encode(raw).decode("ascii")


def canonical_cases():
    names = [
        "utf-8",
        "utf8",
        "UTF-8",
        "utf_8",
        "utf-8-sig",
        "utf_16",
        "UTF-16LE",
        "utf-16-be",
        "utf-32",
        "utf-32-le",
        "utf-32-be",
        "gb18030",
        "GBK",
        "cp936",
        "big5",
        "shift_jis",
        "shift-jis",
        "sjis",
        "cp932",
        "euc-kr",
        "euckr",
        "cp1252",
        "windows-1252",
        "latin-1",
        "latin1",
        "iso-8859-1",
        "ascii",
        "us-ascii",
        "",
        "   ",
        "nope",
        "not-a-codec",
    ]
    out = []
    for name in names:
        try:
            expected = te.canonical_encoding(name)
        except LookupError:
            expected = None
        out.append({"input": name, "expected": expected})
    return out


def bom_cases():
    cases = [
        codecs.BOM_UTF32_LE + "hi".encode("utf-32-le"),
        codecs.BOM_UTF32_BE + "hi".encode("utf-32-be"),
        codecs.BOM_UTF8 + b"hi",
        codecs.BOM_UTF16_LE + "hi".encode("utf-16-le"),
        codecs.BOM_UTF16_BE + "hi".encode("utf-16-be"),
        b"plain",
        b"",
        codecs.BOM_UTF16_LE,
        b"\xef\xbb",
    ]
    out = []
    for raw in cases:
        hit = te.detect_bom(raw)
        out.append(
            {
                "raw": b64(raw),
                "expected": None if hit is None else {"bom": b64(hit[0]), "encoding": hit[1]},
            }
        )
    return out


def binary_cases():
    cases = [
        b"",
        b"hello",
        b"a\x00b",
        b"a" * 8191 + b"\x00",
        b"a" * 8192 + b"\x00",
        b"\x00" * 9000,
    ]
    return [{"raw": b64(raw), "expected": te.looks_binary(raw)} for raw in cases]


def decode_case(raw: bytes, encoding=None):
    try:
        decoded = te.decode_file_bytes(raw, encoding)
        expected = {
            "ok": True,
            "text": decoded.text,
            "encoding": decoded.encoding,
            "bom": b64(decoded.bom),
            "requested": decoded.requested,
        }
    except (te.DecodeError, te.EncodeError) as exc:
        expected = {"ok": False, "error": exc.to_dict()}
    return {"raw": b64(raw), "encoding": encoding, "expected": expected}


def decode_cases():
    gbk_text = "第一行：中文\n第二行：内容\n".encode("gbk")
    cases = [
        (b"hello\n", None),
        (codecs.BOM_UTF8 + b"hello\n", None),
        (codecs.BOM_UTF8 + b"hello\n", "gbk"),
        (b"ab\xffcd", None),
        (b"ab\xe4\xb8", None),
        (b"", None),
        (gbk_text, None),
        (gbk_text, "gbk"),
        (gbk_text, "GBK"),
        (gbk_text, "NOPE"),
        ("hello\n世界\n".encode("utf-16"), None),
        ("hello\n世界\n".encode("utf-16"), "utf-8"),
        ("hello\n世界\n".encode("utf-16-le"), "utf-16-le"),
        (b"h\x00i", "utf-16-le"),
        (b"\x00\xd8h\x00", "utf-16-le"),
        ("hi".encode("utf-32-le"), "utf-32-le"),
        (codecs.BOM_UTF32_BE + "hi".encode("utf-32-be"), None),
        (b"\x00\x00\x11\x00", "utf-32-le"),
        ("😀".encode("gb18030"), "gb18030"),
        (b"\xb5\xda\xd2", "gbk"),
        (b"abc\xff", "gbk"),
        ("中文".encode("big5"), "big5"),
        ("日本語".encode("shift_jis"), "shift_jis"),
        ("漢字".encode("cp932") + b"\x87\x90", "cp932"),
        ("한글".encode("euc-kr"), "euc-kr"),
        (b"\x80\x99", "cp1252"),
        (b"\x81", "cp1252"),
        (b"\x80\xff", "latin-1"),
        (b"plain", "ascii"),
        (b"\x80", "ascii"),
        (b"hi", "utf-8-sig"),
    ]
    return [decode_case(raw, encoding) for raw, encoding in cases]


def encode_case(text: str, encoding: str):
    try:
        raw = te.encode_text(text, encoding)
        expected = {"ok": True, "bytes": b64(raw)}
    except (te.DecodeError, te.EncodeError) as exc:
        expected = {"ok": False, "error": exc.to_dict()}
    return {"text": text, "encoding": encoding, "expected": expected}


def encode_cases():
    cases = [
        ("hello\n", "utf-8"),
        ("hello\n", "utf-8-sig"),
        ("hi", "utf-16"),
        ("hi", "utf-16-le"),
        ("hi", "utf-16-be"),
        ("hi", "utf-32"),
        ("hi", "utf-32-le"),
        ("hi", "utf-32-be"),
        ("第一行：内容\n", "gbk"),
        ("😀", "gb18030"),
        ("中文", "big5"),
        ("日本語", "shift_jis"),
        ("漢字", "cp932"),
        ("한글", "euc-kr"),
        ("€™", "cp1252"),
        ("café", "latin-1"),
        ("plain", "ascii"),
        ("内容😀", "gbk"),
        ("café", "ascii"),
        ("é", "latin-1"),
        ("hi", "nope"),
        ("hi", ""),
    ]
    return [encode_case(text, encoding) for text, encoding in cases]


def suggest_cases():
    gbk_text = "第一行：中文\n".encode("gbk")
    long_gbk = (
        "第一行：中文内容测试。\n第二行：更多中文内容用于编码探测。\n" * 80
    ).encode("gbk")
    cases = [
        gbk_text,
        "hello\n".encode("utf-16-le"),
        b"\x80\xff\xfd",
        b"",
        b"plain ascii\n",
        codecs.BOM_UTF16_LE + b"h\x00",
        codecs.BOM_UTF8 + b"hello",
        codecs.BOM_UTF32_LE + "hi".encode("utf-32-le"),
        "中文".encode("big5"),
        "日本語".encode("shift_jis"),
        "한글".encode("euc-kr"),
        "Café déjà vu, garçon. Très bien, merci.\n".encode("cp1252"),
        "Всеки човек има право на образование.\n".encode("cp1251"),
        "hello\nworld\n".encode("utf-16-be"),
        long_gbk,
        b'<meta charset="gbk">' + gbk_text,
        b"\x00\x01\x02\x03\x04\x05",
    ]
    return [{"raw": b64(raw), "expected": te.suggest_encodings(raw)} for raw in cases]


def capture_cases():
    gbk_text = "第一行：中文\n".encode("gbk")
    cases = [
        b"plain utf8\n",
        b"",
        gbk_text,
        "hello\n".encode("utf-16"),
        b"abc\xffdef",
        b"\x80\x99",
        b"\x81\xfe",
        b"ascii only",
        "Café déjà vu, garçon.\n".encode("cp1252"),
        "Всеки човек има право.\n".encode("cp1251"),
    ]
    out = []
    for raw in cases:
        text, encoding, replaced = containment.decode_capture(raw)
        out.append(
            {
                "raw": b64(raw),
                "expected": {"text": text, "encoding": encoding, "replaced": replaced},
            }
        )
    return out


def main():
    payload = {
        "_source": "agent/tools/text_encoding.py; agent/tools/exec_command/containment.py::decode_capture",
        "_detector": "charset-normalizer enabled (source venv; Rust ports the 3.4.9 ranking)",
        "canonical": canonical_cases(),
        "boms": bom_cases(),
        "binary": binary_cases(),
        "decode": decode_cases(),
        "encode": encode_cases(),
        "suggest": suggest_cases(),
        "capture": capture_cases(),
    }
    text = json.dumps(payload, ensure_ascii=False, indent=1) + "\n"
    (HERE / "text_encoding.json").write_text(text, encoding="utf-8", newline="\n")
    print("wrote text_encoding.json", len(text))


if __name__ == "__main__":
    main()
