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
        "utf_8_sig",
        "utf_8_sig ",
        "windows.1252",
        "iso.8859.2",
        "utf.8",
        "cp.1252",
        "utf-8-sig",
        "utf_16",
        "UTF-16LE",
        "utf-16-be",
        "utf-32",
        "utf-32-le",
        "utf-32-be",
        "utf7",
        "utf-7",
        "gb18030",
        "GBK",
        "cp936",
        "gb2312",
        "big5",
        "big5hkscs",
        "big5-hkscs",
        "cp950",
        "cp949",
        "shift_jis",
        "shift-jis",
        "sjis",
        "cp932",
        "shift_jis_2004",
        "shift_jisx0213",
        "euc_jp",
        "euc-jis",
        "euc_jis_2004",
        "euc_jisx0213",
        "euc-kr",
        "euckr",
        "johab",
        "hz",
        "iso2022_jp",
        "iso2022_jp_2",
        "iso2022_kr",
        "cp1252",
        "windows-1252",
        "cp1250",
        "windows-1250",
        "cp1251",
        "windows-1251",
        "koi8-r",
        "koi8_u",
        "iso-8859-2",
        "iso8859_2",
        "macintosh",
        "mac-roman",
        "hp-roman8",
        "tis-620",
        "mac-cyrillic",
        "cp437",
        "cp850",
        "cp866",
        "ptcp154",
        "kz1048",
        "latin-1",
        "latin1",
        "iso-8859-1",
        "ascii",
        "us-ascii",
        "",
        "   ",
        "nope",
        "not-a-codec",
        "mac_arabic",
        "mac-arabic",
        "mac_croatian",
        "mac-croatian",
        "mac_farsi",
        "mac-farsi",
        "mac_romanian",
        "mac-romanian",
        "palmos",
        "oem",
        "mbcs",
        "ansi",
        "dbcs",
        "charmap",
        "unicode_escape",
        "unicode-escape",
        "raw_unicode_escape",
        "raw-unicode-escape",
        "punycode",
        "idna",
        "mac.arabic",
        "unicode.escape",
        "macarabic",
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
    cp1251_text = "Всеки човек има право на образование.\n".encode("cp1251")
    cp1250_text = "Příliš žluťoučký kůň úpěl ďábelské ódy.\n".encode("cp1250")
    iso8859_2_text = "Zażółć gęślą jaźń\n".encode("iso8859-2")
    koi8_r_text = "Привет, мир!\n".encode("koi8-r")
    mac_roman_text = "Café déjà vu, garçon.\n".encode("mac_roman")
    cp437_text = "Café £ ¥\n".encode("cp437")
    cp850_text = "Café £ ¥\n".encode("cp850")
    tis620_text = "สวัสดีครับ\n".encode("tis-620")
    big5hkscs_text = "香港嘅嘢\n".encode("big5hkscs")
    cp949_text = "똠방각하\n".encode("cp949")
    cp950_text = "繁體中文\n".encode("cp950")
    gb2312_text = "中文简体\n".encode("gb2312")
    euc_jp_text = "日本語と丂\n".encode("euc_jp")
    euc_jis_2004_text = "日本語殛\n".encode("euc_jis_2004")
    euc_jisx0213_text = "日本語鬝\n".encode("euc_jisx0213")
    sjis_2004_text = "日本語俱\n".encode("shift_jis_2004")
    sjis_x0213_text = "日本語殛\n".encode("shift_jisx0213")
    johab_text = "한글\n".encode("johab")
    hz_text = "中文~abc\n".encode("hz")
    iso_jp_text = "a日¥b本\x1b\u3000\n".encode("iso2022_jp")
    iso_jp1_text = "丂é\n".encode("iso2022_jp_1")
    iso_jp2_text = "①한中文丂\n".encode("iso2022_jp_2")
    iso_jp2004_text = "①丂𠀋\n".encode("iso2022_jp_2004")
    iso_jp3_text = "①丂𠀋\n".encode("iso2022_jp_3")
    iso_jpext_text = "ｱｲｳ¥丂\n".encode("iso2022_jp_ext")
    iso_kr_text = "a한글b\n".encode("iso2022_kr")
    utf7_text = "a+日b+～\n".encode("utf-7")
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
        (cp1251_text, "cp1251"),
        (cp1251_text, "windows-1251"),
        (cp1250_text, "cp1250"),
        (iso8859_2_text, "iso-8859-2"),
        (koi8_r_text, "koi8-r"),
        (mac_roman_text, "mac-roman"),
        (cp437_text, "cp437"),
        (cp850_text, "cp850"),
        (tis620_text, "tis-620"),
        (big5hkscs_text, "big5hkscs"),
        (cp949_text, "cp949"),
        (cp950_text, "cp950"),
        (gb2312_text, "gb2312"),
        (euc_jp_text, "euc_jp"),
        (euc_jis_2004_text, "euc_jis_2004"),
        (euc_jisx0213_text, "euc_jisx0213"),
        (sjis_2004_text, "shift_jis_2004"),
        (sjis_x0213_text, "shift_jisx0213"),
        (johab_text, "johab"),
        (hz_text, "hz"),
        (iso_jp_text, "iso2022_jp"),
        (iso_jp1_text, "iso2022_jp_1"),
        (iso_jp2_text, "iso2022_jp_2"),
        (iso_jp2004_text, "iso2022_jp_2004"),
        (iso_jp3_text, "iso2022_jp_3"),
        (iso_jpext_text, "iso2022_jp_ext"),
        (iso_kr_text, "iso2022_kr"),
        (utf7_text, "utf-7"),
        # invalid bytes and truncated sequences: byte_offset must match
        (b"abc\x98def", "cp1251"),
        (b"abc\x81", "cp1250"),
        (b"ab\xffcd", "koi8-r"),
        (b"\xa1\x40\xa1", "big5"),
        (b"abc\x81", "big5hkscs"),
        (b"abc\x8f\xa1", "euc_jp"),
        (b"abc\x8f\xa1\xa1\xff", "euc_jp"),
        (b"abc\x81\x30\x81", "gb18030"),
        (b"abc\x81\x30\x81\x30\xff", "gb18030"),
        (b"abc~", "hz"),
        (b"abc~{AB", "hz"),
        (b"abc\x1b$", "iso2022_jp"),
        (b"abc\x1b$B!", "iso2022_jp"),
        (b"abc\x1b(Jx\x80", "iso2022_jp"),
        (b"abc\x1b$)C\x0e\x80", "iso2022_kr"),
        (b"abc+xyz", "utf-7"),
        (b"abc+AG!", "utf-7"),
        (b"abc\x80def", "utf-7"),
        (b"\xa4\xd4", "euc_kr"),
        (b"abc\x87\x40", "cp932"),
        # ADR-300: CPython codecs outside the detector's 99 IANA names
        ("مرحبا\n".encode("mac_arabic"), "mac_arabic"),
        ("Café مرحبا\n".encode("mac_arabic"), "mac-arabic"),
        ("Café čćžšđ\n".encode("mac_croatian"), "mac_croatian"),
        ("سلام\n".encode("mac_farsi"), "mac_farsi"),
        ("Café șț\n".encode("mac_romanian"), "mac_romanian"),
        ("Café €\n".encode("palmos"), "palmos"),
        (b"Caf\xe9\n", "charmap"),
        (b"plain", "charmap"),
        ("第一行：中文\n".encode("mbcs"), "mbcs"),
        ("第一行：中文\n".encode("mbcs"), "oem"),
        (b"ab\xff", "mbcs"),
        (b"ab\xff", "oem"),
        (b"a\\nb\\u65e5\\U0001F600\n", "unicode_escape"),
        (b"a\\nb\\u65e5\\U0001F600\n", "raw_unicode_escape"),
        (b"abc\\x4", "unicode_escape"),
        (b"abc\\u12", "raw_unicode_escape"),
        ("bücher".encode("punycode"), "punycode"),
        ("bücher.example".encode("idna"), "idna"),
        (b"xn--bcher-kva.jp", "idna"),
        (b"ab.cd\x80", "idna"),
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
        ("Всеки човек\n", "cp1251"),
        ("Příliš žluťoučký kůň\n", "cp1250"),
        ("Zażółć gęślą jaźń\n", "iso8859-2"),
        ("Привет, мир!\n", "koi8-r"),
        ("Café déjà vu\n", "mac-roman"),
        ("Café £ ¥\n", "cp437"),
        ("Café £ ¥\n", "cp850"),
        ("สวัสดีครับ\n", "tis-620"),
        ("€", "cp1250"),
        ("한", "cp1251"),
        ("香港嘅嘢\n", "big5hkscs"),
        ("똠방각하\n", "cp949"),
        ("繁體中文\n", "cp950"),
        ("中文简体\n", "gb2312"),
        ("日本語と丂\n", "euc_jp"),
        ("日本語殛\n", "euc_jis_2004"),
        ("日本語鬝\n", "euc_jisx0213"),
        ("日本語俱\n", "shift_jis_2004"),
        ("日本語俱\n", "shift_jisx0213"),
        ("한글\n", "johab"),
        ("😀", "big5"),
        ("😀", "cp949"),
        ("😀", "gb2312"),
        # duplicate mappings: CPython's choice, not a plain reverse lookup
        ("≪", "cp932"),
        ("∑", "cp932"),
        ("十", "big5"),
        ("═", "cp950"),
        ("¥", "shift_jis"),
        ("‾", "euc_jp"),
        ("¢", "cp932"),
        ("殛", "euc_jis_2004"),
        ("鬝", "euc_jisx0213"),
        # euc_kr decomposes UHC syllables into jamo
        ("갂", "euc_kr"),
        ("ㅤ", "euc_kr"),
        ("갂", "cp949"),
        # stateful encoders
        ("a+日b+～\n", "utf-7"),
        ("日+", "utf-7"),
        ("a~b中文~", "hz"),
        ("a日¥b本\x1b\u3000\n", "iso2022_jp"),
        ("丂é", "iso2022_jp_1"),
        ("①한中文丂", "iso2022_jp_2"),
        ("①丂𠀋", "iso2022_jp_2004"),
        ("①丂𠀋", "iso2022_jp_3"),
        ("ｱｲｳ¥丂", "iso2022_jp_ext"),
        ("a한글b", "iso2022_kr"),
        ("한", "iso2022_jp"),
        ("～", "iso2022_jp_2004"),
        ("～", "iso2022_jp_3"),
        ("¥", "iso2022_jp_2004"),
        # ADR-300: codecs outside the detector's 99 IANA names
        ("مرحبا\n", "mac_arabic"),
        ("Café مرحبا\n", "mac-arabic"),
        ("Café čćžšđ\n", "mac_croatian"),
        ("سلام\n", "mac_farsi"),
        ("Café șț\n", "mac_romanian"),
        ("Café €\n", "palmos"),
        ("日", "mac_arabic"),
        ("Café\n", "charmap"),
        ("日", "charmap"),
        ("a\nb\tc\\d", "unicode_escape"),
        ("é日😀", "unicode_escape"),
        ("a\nb\tc\\d", "raw_unicode_escape"),
        ("é日😀", "raw_unicode_escape"),
        ("bücher", "punycode"),
        ("日本語", "punycode"),
        ("", "punycode"),
        ("bücher.example", "idna"),
        ("BÜCHER.example", "idna"),
        ("日本語.jp", "idna"),
        ("a.", "idna"),
        ("straße", "idna"),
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
