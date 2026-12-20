// Evidence for the event log's display-only text tools (ADR-274).
//
// `web-admin/src/utils/textTransforms.js` is plain JavaScript: JSON formatting,
// unicode escapes, string escaping, top-level field extraction for the clean
// dialog and the chip order the UI renders. The Rust port must match every
// output byte for byte, including the "leave unchanged" cases.
//
// Run from anywhere with node:
//
//   node dao-rs/fixtures/gen_text_transforms.mjs

import { writeFileSync } from "node:fs"
import { fileURLToPath, pathToFileURL } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const pyRoot = join(here, "..", "..", "..", "ngy-py-agent")
const source = join(pyRoot, "web-admin", "src", "utils", "textTransforms.js")
const mod = await import(pathToFileURL(source).href)

const jsonInputs = [
  '{"a":1,"b":[true,null,"中文"]}',
  "[1, 2, {\"x\": \"y\"}]",
  "hello",
  "{bad",
  '  {"z": 0}  ',
  "",
]
const unicodeInputs = ["Hello 世界 😀", "\\u4e2d\\u6587", "\\u{1F600}", "", "plain"]
const escapeInputs = ['a\nb\t"c"\\d', "line\r\nnext", "", "plain"]
const unescapeInputs = [
  'a\\nb\\tc\\"d\\\\e',
  "\\u4e2d",
  "\\x",
  "trailing\\",
  '\\b\\f\\r\\n\\t\\/',
  "",
]
const fieldInputs = [
  '{"command":"echo hi","count":3,"nested":{"a":1},"list":[1,2],"empty":{},"none":null}',
  "[1,2]",
  "not json",
  '  {"a": "b"}  ',
  "null",
  "",
]
const fieldList = [
  { name: "a", value: "x" },
  { name: "b", value: "line1\nline2" },
]

const output = {
  transforms: mod.TEXT_TRANSFORMS.map((item) => ({
    label: item.label,
    json_only: Boolean(item.jsonOnly),
  })),
  is_json: jsonInputs.map((text) => ({ text, expected: mod.isJsonText(text) })),
  format: jsonInputs.map((text) => ({ text, expected: mod.formatJsonText(text) })),
  minify: jsonInputs.map((text) => ({ text, expected: mod.minifyJsonText(text) })),
  to_unicode: unicodeInputs.map((text) => ({
    text,
    expected: mod.toUnicodeEscapes(text),
  })),
  from_unicode: unicodeInputs.map((text) => ({
    text,
    expected: mod.fromUnicodeEscapes(text),
  })),
  escape: escapeInputs.map((text) => ({ text, expected: mod.escapeText(text) })),
  unescape: unescapeInputs.map((text) => ({ text, expected: mod.unescapeText(text) })),
  fields: fieldInputs.map((text) => ({
    text,
    expected: mod.jsonFieldEntries(text),
  })),
  fields_to_json: { fields: fieldList, expected: mod.fieldsToJsonText(fieldList) },
}

writeFileSync(
  join(here, "text_transforms.json"),
  `${JSON.stringify(output, null, 1)}\n`,
  "utf8",
)
console.log("wrote text_transforms.json")
