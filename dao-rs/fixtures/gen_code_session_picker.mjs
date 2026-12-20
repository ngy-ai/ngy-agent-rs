// Evidence for the code-mode session switcher (ADR-277).
//
// The picker's two pure rules live in JSX: `App.jsx` filters the conversation
// list to the code workspace, and `CodeSessionPicker.jsx` orders it newest
// first by `updated_at || created_at` (`sessionTime`). This script pulls those
// exact expressions out of the two source files, evaluates them, and records
// the filtered / ordered ids for a corpus that covers the fallback timestamp
// and a tie.
//
// Run from anywhere with node:
//
//   node dao-rs/fixtures/gen_code_session_picker.mjs

import { readFileSync, writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const pyRoot = join(here, "..", "..", "..", "ngy-py-agent")
const pickerSource = readFileSync(
  join(pyRoot, "web-admin", "src", "components", "code", "CodeSessionPicker.jsx"),
  "utf8",
)
const appSource = readFileSync(join(pyRoot, "web-admin", "src", "App.jsx"), "utf8")

const sessionTimeMatch = pickerSource.match(/const sessionTime = ([^\n]+)/)
if (!sessionTimeMatch) throw new Error("sessionTime declaration not found")
const orderedMatch = pickerSource.match(/const ordered = ([^\n]+)/)
if (!orderedMatch) throw new Error("ordered declaration not found")
const filterMatch = appSource.match(
  /sessions\.filter\(\(item\) => \(item\.workspace_id \|\| ""\) === \(codeWorkspaceId \|\| ""\)\)/,
)
if (!filterMatch) throw new Error("codeSessions filter not found in App.jsx")

/* eslint-disable no-new-func */
const sessionTime = new Function(
  "item",
  `return (${sessionTimeMatch[1]})(item)`,
)
const order = new Function(
  "sessions",
  "sessionTime",
  `return ${orderedMatch[1].replace("[...sessions]", "sessions.slice()")}`,
)
const filterByWorkspace = new Function(
  "sessions",
  "codeWorkspaceId",
  `return ${filterMatch[0]}`,
)

const sessions = [
  {
    session_id: "s-old",
    name: "older",
    workspace_id: "w-1",
    updated_at: "2026-12-01T10:00:00+00:00",
    created_at: "2026-11-01T10:00:00+00:00",
    task_count: 2,
  },
  {
    session_id: "s-new",
    name: "newer",
    workspace_id: "w-1",
    updated_at: "2026-12-20T09:00:00+00:00",
    created_at: "2026-12-01T09:00:00+00:00",
    task_count: 0,
  },
  {
    session_id: "s-created-only",
    name: "created only",
    workspace_id: "w-1",
    updated_at: "",
    created_at: "2026-12-10T09:00:00+00:00",
    task_count: 5,
  },
  {
    session_id: "s-tie-first",
    name: "tie first",
    workspace_id: "w-2",
    updated_at: "2026-12-15T12:00:00+00:00",
    created_at: "2026-12-01T12:00:00+00:00",
    task_count: 1,
  },
  {
    session_id: "s-tie-second",
    name: "tie second",
    workspace_id: "w-2",
    updated_at: "2026-12-15T12:00:00+00:00",
    created_at: "2026-12-02T12:00:00+00:00",
    task_count: 3,
  },
  {
    session_id: "s-no-workspace",
    name: "orphan",
    workspace_id: null,
    updated_at: "2026-12-19T00:00:00+00:00",
    created_at: "2026-12-19T00:00:00+00:00",
    task_count: 0,
  },
]

const workspaceCases = ["w-1", "w-2", ""].map((workspaceId) => {
  const filtered = filterByWorkspace(sessions, workspaceId)
  const ordered = order(filtered, sessionTime)
  return {
    workspaceId,
    filteredIds: filtered.map((item) => item.session_id),
    orderedIds: ordered.map((item) => item.session_id),
  }
})

const ordering = {
  sessions,
  orderedIds: order(sessions, sessionTime).map((item) => item.session_id),
}

writeFileSync(
  join(here, "code_session_picker.json"),
  `${JSON.stringify({ workspaceCases, ordering }, null, 1)}\n`,
  "utf8",
)
console.log("wrote code_session_picker.json")
