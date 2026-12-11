// Evidence for the whitelist page's search, tool filter and pagination.
//
// `PermissionRulesManager.jsx` is the only admin panel in the source that pages: the
// remembered approvals pile up, so it shows ten at a time and clamps the page number
// when the list shrinks under it. All of that is browser code — the filter predicate,
// the tool counts, `totalPages`, `currentPage`, the slice — so the only honest way to
// record it is to run it.
//
// This script cuts the component's statements out by text (from `const PAGE_SIZE` to
// `const renderList`), replaces the four `useState` initial values with injected
// arguments and `useMemo` with an immediate call, and then calls the component itself
// once per case. If the source renames the state the injection throws instead of
// silently measuring the wrong thing.
//
// Run from the Python repository so the relative paths resolve through its `rust`
// symlink:
//
//   cd E:\projects\ngy-py-agent && node rust/dao-rs/fixtures/gen_permission_search.mjs
//
// The corpus is the real `data/permission_rules.json` (12 rules, 4 tools), so page 2
// is not hypothetical: the file as it stands today is already longer than one page.

import { readFileSync, writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(here, "..", "..") // .../ngy-rust-agent
const pyRoot = join(repoRoot, "..", "ngy-py-agent")
const admin = join(pyRoot, "web-admin", "src", "components", "admin")

const sharedSource = readFileSync(join(admin, "shared.jsx"), "utf8")
const managerSource = readFileSync(join(admin, "PermissionRulesManager.jsx"), "utf8")
const rulesFile = JSON.parse(readFileSync(join(pyRoot, "data", "permission_rules.json"), "utf8"))

/** The source text of a top-level declaration, from its first brace to the one that closes it. */
function blockAfter(source, marker, open = "{", close = "}") {
  const start = source.indexOf(marker)
  if (start < 0) throw new Error(`not found: ${marker}`)
  const index = source.indexOf(open, start)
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
/* eslint-disable no-new-func */
const matchesKeyword = new Function(
  `${matchesSource.replace(/^export /, "")}\nreturn matchesKeyword;`,
)()
if (typeof matchesKeyword !== "function") throw new Error("matchesKeyword did not evaluate")

/** Replace exactly one occurrence, or say how many were found. */
function inject(source, from, to) {
  const count = source.split(from).length - 1
  if (count !== 1) throw new Error(`expected 1 of ${from}, found ${count}`)
  return source.replace(from, to)
}

const start = managerSource.indexOf("const PAGE_SIZE")
const end = managerSource.indexOf("  const renderList")
if (start < 0 || end < 0 || end < start) throw new Error("the component's shape changed")

let body = managerSource.slice(start, end)
body = inject(body, "export default function", "function")
// The four hooks, in declaration order: the two writes' `busy` stays empty and the
// three pieces of list state come from the case.
body = inject(body, 'const [search, setSearch] = useState("")', "const [search, setSearch] = useState(SEARCH)")
body = inject(
  body,
  'const [toolFilter, setToolFilter] = useState("")',
  "const [toolFilter, setToolFilter] = useState(TOOL_FILTER)",
)
body = inject(body, "const [page, setPage] = useState(1)", "const [page, setPage] = useState(PAGE)")

// The component returns JSX below `renderList`, which is exactly where the cut is, so
// the statements above it are closed by hand and read back as values. They live inside
// a factory because the three pieces of state are arguments: a closure created once
// would hold the first case's values for all of them.
const makeComponent = new Function(
  `return function view(SEARCH, TOOL_FILTER, PAGE) {
${matchesSource.replace(/^export /, "")}
const useMemo = (fn) => fn();
const useState = (init) => [init, () => {}];
${body}
  return { PAGE_SIZE, toolOptions, filtered, totalPages, currentPage, pageRules };
}
return PermissionRulesManager;
}`,
)()

const rules = rulesFile.rules.map((rule) => ({
  tool: rule.tool,
  target: rule.target,
  kind: rule.kind,
  created_at: rule.created_at,
}))

/** One render of the panel's state, with the four rules it reads. */
function view(keyword, filter, page) {
  return makeComponent(keyword, filter, page)({ rules: { rules } })
}

const PAGE_SIZE = view("", "", 1).PAGE_SIZE

// The filters are the four tools the file actually has, the empty one ("全部"), and one
// that no rule names — what a filter points at after the last rule of a tool is removed
// under a refresh. The source keeps the stale value and shows "no match"; the port
// drops it on reload, so the case is here to prove both sides agree on what an
// unmatched filter *filters*, not on what the control then displays.
const filters = ["", ...new Set(rules.map((rule) => rule.tool)), "ghost_tool"]

// Keywords chosen for the branches `matchesKeyword` has (empty, whitespace-only,
// case-only, trimmed) and for the columns the predicate reads: the tool name, whole
// and in part, and the target — file names, paths, the two different project folders,
// the newline-separated programs `code_interpreter` remembers, and punctuation that a
// regex engine would treat as a pattern.
const keywords = [
  "",
  "   ",
  "\t\n ",
  "test.py",
  "TEST.PY",
  "  Test.py  ",
  "ngy-lab",
  "ngy-lab-python",
  "ngy-lab-rust",
  "code_interpreter",
  "write_file",
  "edit_file",
  "exec_command",
  "python ./test.py",
  "os.listdir",
  "def add",
  "import os",
  "E:",
  "e:/projects",
  "/e/projects",
  "pyproject.toml",
  "-",
  ".",
  "/",
  "\\",
  "\n",
  "not-a-real-needle",
]

// Pages 1, 2 and 3: page 1 is every case, page 2 is only reachable when a filter leaves
// more than ten rules, and page 3 is always past the end, so `Math.min` has to clamp.
const pages = [1, 2, 3]

const cases = []
for (const keyword of keywords) {
  for (const filter of filters) {
    for (const page of pages) {
      const state = view(keyword, filter, page)
      cases.push({
        keyword,
        filter,
        page,
        filtered: state.filtered.map((rule) => rules.indexOf(rule)),
        total_pages: state.totalPages,
        current_page: state.currentPage,
        rows: state.pageRules.map((rule) => rules.indexOf(rule)),
      })
    }
  }
}

const options = view("", "", 1).toolOptions

const output = {
  _source:
    "web-admin/src/components/admin/PermissionRulesManager.jsx (filter, tool counts, pagination) evaluated by node, with shared.jsx::matchesKeyword",
  page_size: PAGE_SIZE,
  // The whole list is unfiltered here: `toolOptions` is computed from it, never from the
  // filtered rows, which is why the dropdown keeps offering a tool after a search hides
  // all of its rules.
  tool_options: options,
  filters,
  keywords,
  pages,
  rules,
  cases,
}

writeFileSync(join(here, "permission_search.json"), `${JSON.stringify(output, null, 1)}\n`, "utf8")

const sample = cases.filter(
  (entry) => entry.keyword === "" && ["", "ghost_tool", "write_file"].includes(entry.filter),
)
console.log(`cases: ${cases.length}, rules: ${rules.length}, page size: ${PAGE_SIZE}`)
console.log(`options: ${options.map(([tool, count]) => `${tool}(${count})`).join(" ")}`)
console.log(
  sample
    .map(
      (entry) =>
        `${JSON.stringify(entry.filter)} p${entry.page} -> ${entry.current_page}/${entry.total_pages} rows=${entry.rows.length}`,
    )
    .join("\n"),
)
