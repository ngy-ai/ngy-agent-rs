#!/usr/bin/env python3
"""Append keys to all six locale bundles at once.

The bundles must keep the same key set — `i18n::every_bundle_carries_the_same_keys`
turns a missing key into a red test, but it can only say *which* key is missing,
not which file forgot it. This tool takes one JSON file with the key and its six
translations, so a batch cannot be added to five languages and forgotten in the
sixth:

    {"guiFoo": {"en": "Foo", "zh-CN": "福", "zh-TW": "福", "fr": "Foo", "de": "Foo", "ru": "Фу"}}

Usage: python tools/i18n_add.py keys.json [--check]

`--check` only reports (keys missing from which bundle, keys that already exist
with a different value) and exits non-zero; no file is written. New keys are
appended in the order given, so a batch stays readable as a batch, and re-running
the same file is a no-op.
"""

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOCALES = ROOT / "locales"
CODES = ["en", "zh-CN", "zh-TW", "fr", "de", "ru"]
CHECK_ONLY = "--check" in sys.argv


def load(code: str) -> dict:
    with open(LOCALES / f"{code}.json", encoding="utf-8") as handle:
        return json.load(handle)


def dump(code: str, data: dict) -> None:
    text = json.dumps(data, ensure_ascii=False, indent=2) + "\n"
    with open(LOCALES / f"{code}.json", "w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def main() -> int:
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if len(args) != 1:
        print(__doc__)
        return 2
    batch = json.loads(Path(args[0]).read_text(encoding="utf-8"))
    bundles = {code: load(code) for code in CODES}

    problems = []
    for key, translations in batch.items():
        missing = [code for code in CODES if code not in translations]
        if missing:
            problems.append(f"{key}: 缺少 {', '.join(missing)}")
        for code in CODES:
            if code not in translations:
                continue
            existing = bundles[code].get(key)
            if existing is not None and existing != translations[code]:
                problems.append(f"{key} 已在 {code}.json 里，值不同：{existing!r} → {translations[code]!r}")
            if not str(translations[code]).strip():
                problems.append(f"{key}: {code} 是空的")

    if problems:
        for line in problems:
            print("!", line)
        if CHECK_ONLY:
            return 1
    added = {code: 0 for code in CODES}
    for key, translations in batch.items():
        for code in CODES:
            if key in bundles[code]:
                continue
            bundles[code][key] = translations[code]
            added[code] += 1

    if CHECK_ONLY:
        print("check ok:", ", ".join(f"{code}+{n}" for code, n in added.items()))
        return 0 if not problems else 1

    for code in CODES:
        if added[code]:
            dump(code, bundles[code])
    print("added:", ", ".join(f"{code}+{n}" for code, n in added.items()), f"({len(bundles['en'])} keys)")
    return 0 if not problems else 1


if __name__ == "__main__":
    sys.exit(main())
