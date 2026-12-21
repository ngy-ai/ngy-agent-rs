"""Generate `fixtures/codec_cases.json`: decode outcomes for the codecs whose
strict decoder is not `charset-normalizer-core` (ADR-300).

Run from anywhere::

    E:\\projects\\ngy-py-agent\\.venv\\Scripts\\python.exe rust/crates/agent-rs/fixtures/gen_codec_cases.py

The corpus is curated plus deterministic fuzz over the escape alphabets and
IDNA label shapes. Each row records CPython's outcome:

- `{"text": "..."}` — strict decode succeeded;
- `{"start": n}` — `UnicodeDecodeError.start` (the value `decode_file_bytes`
  reports as `byte_offset`);
- `{"plain_error": true}` — a plain `UnicodeError` (CPython's `idna` /
  `punycode` codecs raise these without positions; the Rust port maps them to
  `decode_failed` at offset 0);
- `{"surrogate": true}` — CPython kept a lone surrogate, which Rust `String`
  cannot represent (the Rust port returns an error instead).
"""

from __future__ import annotations

import base64
import json
import random
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "codec_cases.json"


def b64(raw: bytes) -> str:
    return base64.b64encode(raw).decode("ascii")


def outcome(raw: bytes, codec: str) -> dict:
    try:
        text = raw.decode(codec)
    except UnicodeDecodeError as exc:
        return {"start": exc.start}
    except UnicodeError:
        return {"plain_error": True}
    if any(0xD800 <= ord(ch) <= 0xDFFF for ch in text):
        return {"surrogate": True}
    return {"text": text}


def cases(codec: str, corpus: list[bytes]) -> list[dict]:
    return [{"raw": b64(raw), **outcome(raw, codec)} for raw in corpus]


def escape_corpus(seed: int) -> list[bytes]:
    alphabet = [
        b"\\", b"u", b"U", b"x", b"N", b"{", b"}", b"a", b"b", b"f", b"n", b"r", b"t", b"v",
        b"0", b"1", b"7", b"8", b"9", b"f", b"F", b"A", b"g", b" ", b"\n", b"\x00", b"\x80", b"\xff",
    ]
    random.seed(seed)
    corpus = [b"", b"abc", b"\\", b"abc\\", b"\\q", b"\\n", b"\\t", b"\\x41", b"\\xe9", b"\\u65e5",
              b"\\U0001F600", b"\\N{SNOWMAN}", b"\\N{snowman}", b"\\N{LINE FEED}", b"\\N{NULL}",
              b"\\N{SP}", b"\\N{NO SUCH NAME}", b"\\N", b"\\N{", b"\\N{}", b"\\101", b"\\777",
              b"\\400", b"\\7777", b"\\08", b"\\x4", b"\\xzz", b"\\u12", b"\\u123g",
              b"\\U00110000", b"\\ud800", b"\\ud83d\\ude00", b"\\\n", b"a\\\nb",
              b"\\\\u65e5", b"\\\\\\u65e5", b"\\\\\\\\u65e5", b"\\u0041", b"\\U00000041"]
    for _ in range(260):
        length = random.randint(0, 10)
        corpus.append(b"".join(random.choice(alphabet) for _ in range(length)))
    return corpus


def punycode_corpus() -> list[bytes]:
    alphabet = [
        b"a", b"b", b"c", b"z", b"A", b"B", b"Z", b"0", b"5", b"9", b"-", b"!", b".", b"_", b" ",
        b"~",
    ]
    random.seed(19)
    corpus = [b"", b"-", b"a", b"a-", b"abc", b"xn--bcher-kva", b"9ca", b"bcher-kva", b"2D3eAA",
              b"abc!", b"abc\x80", b"a-!", b"A", b"0", b"zzzzzzzzzzzz", b"abc\xff", b"a-b-"]
    for _ in range(260):
        length = random.randint(0, 12)
        corpus.append(b"".join(random.choice(alphabet) for _ in range(length)))
    return corpus


def idna_corpus() -> list[bytes]:
    alphabet = [
        b"a", b"b", b"c", b"z", b"A", b"B", b"Z", b"0", b"5", b"9", b"-", b"!", b"_",
    ]
    random.seed(23)
    corpus = [
        b"", b"abc", b"ABC", b"a..b", b".", b"a.", b"xn--bcher-kva", b"xn--9ca",
        b"xn--bcher-kva.jp", b"xn--bcher-kva.", b"xn--invalid-", b"xn--", b"xn--abc!",
        b"xn--strae-oqa", b"xn--strae-oqa.de", b"xn--bcher-kva.cd\x80", b"ab.cd\x80",
        b"xn--bcher-kva\x80", b"\x80", b"b\xc3\xbccher", b"xn--wgv71a119e.jp",
        b"xn--9ca.xn--wgv71a119e", b"xn--bcher-kva.xn--9ca.", b"a.b.c", b"xn--a",
        b"xn--a-", b"xn--0", b"xn--zz", b"xn--bcher-kva..jp", b"xn--bcher-kva.jp\x80",
    ]
    for _ in range(220):
        label = b"".join(random.choice(alphabet) for _ in range(random.randint(0, 10)))
        if random.random() < 0.6:
            label = b"xn--" + label
        corpus.append(label)
    for _ in range(80):
        first = b"".join(random.choice(alphabet) for _ in range(random.randint(0, 6)))
        second = b"".join(random.choice(alphabet) for _ in range(random.randint(0, 6)))
        corpus.append(first + b"." + second)
    return corpus


def main() -> None:
    payload = {
        "_source": "CPython 3.12 bytes.decode(codec) outcomes for curated + deterministic fuzz corpora",
        "unicode_escape": cases("unicode_escape", escape_corpus(11)),
        "raw_unicode_escape": cases("raw_unicode_escape", escape_corpus(13)),
        "punycode": cases("punycode", punycode_corpus()),
        "idna": cases("idna", idna_corpus()),
    }
    OUT.write_text(json.dumps(payload, indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    print(
        "wrote",
        OUT,
        {key: len(payload[key]) for key in ("unicode_escape", "raw_unicode_escape", "punycode", "idna")},
    )


if __name__ == "__main__":
    main()
