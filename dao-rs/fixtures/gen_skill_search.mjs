// Evidence for the skills page's search box.
//
// The source panel filters in the browser, with `matchesKeyword` from
// `admin/shared.jsx` and the four scopes in `SkillManager.jsx::SEARCH_SCOPE_FIELDS`.
// So the answer to port is a JavaScript function, and the only honest way to record
// it is to run that function: this script pulls both declarations out of the .jsx
// files by text, evaluates them, and writes what they returned.
//
// Run from the Python repository so the relative paths resolve through its `rust`
// symlink:
//
//   cd E:\projects\ngy-py-agent && node rust/dao-rs/fixtures/gen_skill_search.mjs
//
// The corpus is the 28 skills the real scanner found on this machine, already
// recorded in `skills.json` under `live` (real names, real descriptions, paths with
// the `<rootN>` placeholder). It is reused rather than re-scanned so this fixture and
// the scan fixture cannot disagree about what a skill looks like; nothing here reads
// the file system.

import { readFileSync, writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(here, "..", "..") // .../ngy-rust-agent
const pyRoot = join(repoRoot, "..", "ngy-py-agent")
const admin = join(pyRoot, "web-admin", "src", "components", "admin")

const sharedSource = readFileSync(join(admin, "shared.jsx"), "utf8")
const managerSource = readFileSync(join(admin, "SkillManager.jsx"), "utf8")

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

const scanned = JSON.parse(readFileSync(join(here, "skills.json"), "utf8"))
const skills = scanned.live.skills.map((skill) => ({
  name: skill.name,
  display_name: skill.display_name,
  description: skill.description,
  path: skill.path,
  root: skill.root,
}))

// Keywords are chosen for the branches the function has and for the four scopes to
// disagree: the empty needle (everything), the trimmed-to-empty one (also everything
// — a space is not a query), case-only differences, a needle that lives only in a
// description, one that lives only in a path, a name shared by two roots, and text
// that would be a pattern in a regex engine but is plain here (`.`, `-`, `\`, `<`).
const keywords = [
  "",
  "   ",
  "\t\n ",
  "egm",
  "EGM",
  "  Egm  ",
  "eli5",
  "code",
  "code-review",
  "review",
  "checklist",
  "pull requests",
  "skill",
  "docs",
  "文档",
  "视频",
  "svg",
  "isometric",
  "rust",
  "RUST",
  "windows",
  "modeling",
  "-",
  ".",
  "\\",
  "<",
  "root1",
  "root3",
  "e:/",
  "a",
  "Z",
  "not-a-real-needle",
]

const scopeIds = Object.keys(SEARCH_SCOPE_FIELDS)
if (scopeIds.join(",") !== "all,name,description,path") {
  throw new Error(`scope ids changed: ${scopeIds.join(",")}`)
}

const cases = []
for (const keyword of keywords) {
  for (const scope of scopeIds) {
    const fields = SEARCH_SCOPE_FIELDS[scope]
    // Keyed by path: the same folder name can exist under two roots (`eli5` does),
    // and the pair is what the page renders as one row.
    const hits = skills
      .filter((skill) => matchesKeyword(keyword, ...fields(skill)))
      .map((skill) => skill.path)
    cases.push({ keyword, scope, hits })
  }
}

// Which fields each scope reads, recorded so a reader can see what `all` means
// without opening the .jsx. The sentinel values come back out with the `\u0000`
// prefix stripped, so the fixture carries the source's field names verbatim.
const fieldsByScope = {}
for (const [scope, pick] of Object.entries(SEARCH_SCOPE_FIELDS)) {
  fieldsByScope[scope] = pick(
    Object.fromEntries(
      ["display_name", "name", "description", "path", "root"].map((field) => [
        field,
        `\u0000${field}`,
      ]),
    ),
  ).map((value) => value.replace("\u0000", ""))
}

const output = {
  _source:
    "web-admin/src/components/admin/shared.jsx::matchesKeyword + SkillManager.jsx::SEARCH_SCOPE_FIELDS, evaluated by node",
  scopes: scopeIds.map((id) => ({ id, fields: fieldsByScope[id] })),
  keywords,
  skills,
  cases,
}

writeFileSync(join(here, "skill_search.json"), `${JSON.stringify(output, null, 1)}\n`, "utf8")

const summary = cases
  .filter((entry) => ["", "egm", "checklist", "\\"].includes(entry.keyword))
  .map((entry) => `${JSON.stringify(entry.keyword)}/${entry.scope} -> ${entry.hits.length}`)
console.log(`cases: ${cases.length}, skills: ${skills.length}`)
console.log(summary.join("\n"))
