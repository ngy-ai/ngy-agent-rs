// Evidence for the memories page's search box (ADR-026).
//
// The search is not a query — the source panel filters the list it already has, in
// the browser, with `matchesKeyword` from `admin/shared.jsx`. So the answer to port
// is a JavaScript function, and the only honest way to record it is to run that
// function: this script pulls `matchesKeyword` and `SEARCH_SCOPE_FIELDS` out of the
// two .jsx files by text, evaluates them, and writes what they returned.
//
// Run from the Python repository so the relative paths resolve through its `rust`
// symlink:
//
//   cd E:\projects\ngy-py-agent && node rust/dao-rs/fixtures/gen_memory_search.mjs
//
// The corpus is the 19 real notes in `memories.json` — mixed Chinese and English,
// upper and lower case, punctuation. A synthetic corpus would have been easier to
// make pass: the point is to match on the text the library actually holds.

import { readFileSync, writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(here, "..", "..") // .../ngy-rust-agent
const pyRoot = join(repoRoot, "..", "ngy-py-agent")
const admin = join(pyRoot, "web-admin", "src", "components", "admin")

const sharedSource = readFileSync(join(admin, "shared.jsx"), "utf8")
const managerSource = readFileSync(join(admin, "MemoryManager.jsx"), "utf8")

/** The source text of a top-level declaration, from its first brace to the one that closes it. */
function blockAfter(source, marker, open = "{", close = "}") {
  const start = source.indexOf(marker)
  if (start < 0) throw new Error(`not found: ${marker}`)
  let index = source.indexOf(open, start)
  let depth = 0
  for (let cursor = index; cursor < source.length; cursor += 1) {
    const char = source[cursor]
    if (char === open) depth += 1
    else if (char === close) {
      depth -= 1
      if (depth === 0) return source.slice(start, cursor + 1)
    }
  }
  throw new Error(`unbalanced: ${marker}`)
}

const matchesSource = blockAfter(sharedSource, "export function matchesKeyword")
const scopesSource = blockAfter(managerSource, "const SEARCH_SCOPE_FIELDS =")

/* eslint-disable no-new-func */
const matchesKeyword = new Function(
  `${matchesSource.replace(/^export /, "")}\nreturn matchesKeyword;`,
)()
const SEARCH_SCOPE_FIELDS = new Function(`${scopesSource}\nreturn SEARCH_SCOPE_FIELDS;`)()

if (typeof matchesKeyword !== "function") throw new Error("matchesKeyword did not evaluate")

const library = JSON.parse(readFileSync(join(here, "memories.json"), "utf8"))
const memories = library.memories.map((memory) => ({
  memory_id: memory.memory_id,
  name: memory.name,
  type: memory.type,
  description: memory.description,
  body: memory.body,
}))

// Keywords are chosen to cover the four branches the function has: the empty needle
// (everything matches), the trimmed-to-empty needle (also everything — a space is
// not a query), a needle that differs only in case, and needles that would be a
// pattern in a regex engine but are plain text here (`.`, `-`, `(`).
const keywords = [
  "",
  "   ",
  "\t\n ",
  "rust",
  "RUST",
  "  Rust  ",
  "ngy",
  "ngy-lab",
  "rea",
  "svg",
  "uv",
  "-",
  ".",
  "(",
  ":",
  "\\",
  "合规",
  "记忆",
  "node",
  "Node.js",
  "c:\\users",
  "e:/projects",
  "feedback",
  "project",
  "reference",
  "user",
  "009",
  "not-a-real-needle",
]

// The scope ids in the order the panel offers them; the ids are what the fixture
// keys on, and the panel's labels are a translation concern, not a matching one.
const scopeIds = Object.keys(SEARCH_SCOPE_FIELDS)
if (scopeIds.join(",") !== "all,name,type,description,body") {
  throw new Error(`scope ids changed: ${scopeIds.join(",")}`)
}

const cases = []
for (const keyword of keywords) {
  for (const scope of scopeIds) {
    const fields = SEARCH_SCOPE_FIELDS[scope]
    const hits = memories
      .filter((memory) => matchesKeyword(keyword, ...fields(memory)))
      .map((memory) => memory.memory_id)
    cases.push({ keyword, scope, hits })
  }
}

// Which fields each scope reads, recorded so a reader can see what `body` means
// without opening the .jsx: `all` is the same four fields, in source order.
const fieldsByScope = {}
for (const [scope, pick] of Object.entries(SEARCH_SCOPE_FIELDS)) {
  fieldsByScope[scope] = pick(Object.fromEntries(
    ["name", "type", "description", "body"].map((field) => [field, `\u0000${field}`]),
  )).map((value) => value.replace("\u0000", ""))
}

const output = {
  _source:
    "web-admin/src/components/admin/shared.jsx::matchesKeyword + MemoryManager.jsx::SEARCH_SCOPE_FIELDS, evaluated by node",
  scopes: scopeIds.map((id) => ({ id, fields: fieldsByScope[id] })),
  keywords,
  memories,
  cases,
}

writeFileSync(join(here, "memory_search.json"), `${JSON.stringify(output, null, 1)}\n`, "utf8")

const summary = cases
  .filter((entry) => entry.keyword === "" || entry.keyword === "rust" || entry.keyword === "合规")
  .map((entry) => `${JSON.stringify(entry.keyword)}/${entry.scope} -> ${entry.hits.length}`)
console.log(`cases: ${cases.length}, memories: ${memories.length}`)
console.log(summary.join("\n"))
