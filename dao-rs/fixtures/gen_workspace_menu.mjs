// Evidence for the workspace context menu in the task console: the five
// entries and their order, the copy-feedback label mapping, the rename
// prompt's trim/guard rules, the view-root dialog snapshot, copy-root's
// done/failed + 1600 ms reset, and the two delete confirmation phrasings.
//
// `SessionTabs.jsx` owns the menu (`wsMenu`) and its actions; `App.jsx`'s
// `deleteWorkspaceHandler` asks the plain confirm while
// `WorkspaceManager.jsx`'s `handleDelete` appends the workspace name. This
// fixture evaluates those source functions/expressions over edge cases so the
// Rust port is compared with the real rules instead of a second reading.
//
// Run from the repository root (node v26.8.1 via fnm):
//
//   node e:/projects/ngy-rust-agent/dao-rs/fixtures/gen_workspace_menu.mjs

import { readFileSync, writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(here, "..", "..")
const pyRoot = join(repoRoot, "..", "ngy-py-agent")
const admin = join(pyRoot, "web-admin", "src", "components")
const read = (path) => readFileSync(path, "utf8").replace(/\r\n/g, "\n")
const sessionTabs = read(join(admin, "SessionTabs.jsx"))
const app = read(join(pyRoot, "web-admin", "src", "App.jsx"))
const workspaceManager = read(join(admin, "admin", "WorkspaceManager.jsx"))

/** The text from `marker` to the matching closing brace, braces counted. */
function blockFrom(source, marker) {
  const start = source.indexOf(marker)
  if (start < 0) throw new Error(`not found: ${marker}`)
  const open = source.indexOf("{", start)
  let depth = 0
  for (let cursor = open; cursor < source.length; cursor += 1) {
    const char = source[cursor]
    if (char === "{") depth += 1
    else if (char === "}") {
      depth -= 1
      if (depth === 0) return source.slice(start, cursor + 1)
    }
  }
  throw new Error(`unbalanced: ${marker}`)
}

/** The argument text of the first `window.confirm(...)` after `marker`. */
function confirmArgument(source, marker) {
  const at = source.indexOf(marker)
  if (at < 0) throw new Error(`not found: ${marker}`)
  const call = source.indexOf("window.confirm(", at)
  if (call < 0) throw new Error(`not found: window.confirm after ${marker}`)
  const open = call + "window.confirm".length
  let depth = 0
  for (let cursor = open; cursor < source.length; cursor += 1) {
    const char = source[cursor]
    if (char === "(") depth += 1
    else if (char === ")") {
      depth -= 1
      if (depth === 0) return source.slice(open + 1, cursor)
    }
  }
  throw new Error(`unbalanced window.confirm after ${marker}`)
}

// 1. The five menu buttons, in rendered order, with their labels and danger class.
const menuStart = sessionTabs.indexOf("{wsMenu && (")
const menuEnd = sessionTabs.indexOf("{rootPathDialog && (", menuStart)
if (menuStart < 0 || menuEnd < 0) throw new Error("workspace menu JSX not found")
const menuJsx = sessionTabs.slice(menuStart, menuEnd)
const menu = [...menuJsx.matchAll(/<button\b[\s\S]*?<\/button>/g)].map((match) => {
  const block = match[0]
  const danger = block.includes('className="danger"')
  const literal = block.match(/\{translate\("([^"]+)"\)\}/)
  if (literal) return { key: literal[1], danger }
  const dynamic = block.match(/>\s*\{(\w+)\}\s*<\/button>/)
  if (!dynamic) throw new Error(`unknown menu item body: ${block}`)
  return { key: null, dynamic: dynamic[1], danger }
})
if (menu.length !== 5) throw new Error(`expected 5 workspace menu items, got ${menu.length}`)

// 2. `wsCopyLabel`: the three-state label expression.
const copyLabelSource = sessionTabs.match(/const wsCopyLabel =\n([\s\S]*?)\n\n/)
if (!copyLabelSource) throw new Error("wsCopyLabel expression not found")
const copyLabel = new Function(
  "wsCopyState",
  "translate",
  `return ${copyLabelSource[1]}`
)
const copyLabels = {}
for (const state of ["idle", "done", "failed"]) {
  copyLabels[state] = copyLabel(state, (key) => key)
}

const copyFeedbackMs = Number(
  sessionTabs.match(/const COPY_FEEDBACK_MS = (\d+)/)?.[1] ?? NaN
)
if (!Number.isFinite(copyFeedbackMs)) throw new Error("COPY_FEEDBACK_MS not found")

// 3. `beginWorkspaceRename`: prompt default, trim, blank guard, onRenameWorkspace call.
const renameBlock = blockFrom(sessionTabs, "const beginWorkspaceRename = (workspaceId) => {")
function runRename(workspaceId, workspaces, promptReturn) {
  const calls = { prompt: null, renamed: [] }
  const window = {
    prompt: (message, initial) => {
      calls.prompt = { message, initial }
      return promptReturn
    },
  }
  const run = new Function(
    "workspaces",
    "window",
    "translate",
    "onRenameWorkspace",
    `${renameBlock}\nreturn beginWorkspaceRename`
  )(
    workspaces,
    window,
    (key) => `[${key}]`,
    (id, name) => calls.renamed.push([id, name])
  )
  run(workspaceId)
  return calls
}

const demoWorkspace = { workspace_id: "w1", name: "Demo", root_path: "E:/demo" }
const renameCases = [
  { workspace_id: "w1", workspaces: [demoWorkspace], prompt_return: "  Renamed  " },
  { workspace_id: "w1", workspaces: [demoWorkspace], prompt_return: "   " },
  { workspace_id: "w1", workspaces: [demoWorkspace], prompt_return: "" },
  { workspace_id: "w1", workspaces: [demoWorkspace], prompt_return: null },
  { workspace_id: "w1", workspaces: [demoWorkspace], prompt_return: "\t\n\uFEFF Name \u00A0" },
  { workspace_id: "w1", workspaces: [demoWorkspace], prompt_return: " A  B " },
  { workspace_id: "missing", workspaces: [demoWorkspace], prompt_return: "Fresh" },
  { workspace_id: "w1", workspaces: [], prompt_return: "NoWorkspace" },
].map((test) => {
  const calls = runRename(test.workspace_id, test.workspaces, test.prompt_return)
  return { ...test, prompt: calls.prompt, renamed: calls.renamed }
})

// 4. `findWorkspace` + `viewWorkspaceRoot`: the dialog snapshot, missing is a no-op.
const findWorkspaceBlock = sessionTabs.match(/const findWorkspace = \(workspaceId\) =>\s*[\s\S]*?\|\| null/)?.[0]
if (!findWorkspaceBlock) throw new Error("findWorkspace not found")
const viewWorkspaceRootBlock = blockFrom(sessionTabs, "const viewWorkspaceRoot = (workspaceId) => {")
function runViewRoot(workspaceId, workspaces) {
  const dialogs = []
  const run = new Function(
    "workspaces",
    "setRootPathDialog",
    "translate",
    `${findWorkspaceBlock}\n${viewWorkspaceRootBlock}\nreturn viewWorkspaceRoot`
  )(workspaces, (dialog) => dialogs.push(dialog), (key) => `[${key}]`)
  run(workspaceId)
  return dialogs
}
const rootViewCases = [
  {
    workspace_id: "w1",
    workspaces: [{ workspace_id: "w1", name: "Demo", root_path: "E:/demo" }],
  },
  {
    workspace_id: "w2",
    workspaces: [{ workspace_id: "w2", name: "", root_path: "" }],
  },
  {
    workspace_id: "w3",
    workspaces: [{ workspace_id: "w3", name: "NoRoot", root_path: null }],
  },
  { workspace_id: "missing", workspaces: [{ workspace_id: "w1", name: "Demo", root_path: "E:/demo" }] },
].map((test) => {
  const dialogs = runViewRoot(test.workspace_id, test.workspaces)
  return { ...test, dialog: dialogs.length === 0 ? null : dialogs[0], dialog_count: dialogs.length }
})

// 5. `copyWorkspaceRoot`: copied text, done/failed state, timer reset to idle.
const copyBlock = blockFrom(sessionTabs, "const copyWorkspaceRoot = async (workspaceId) => {")
async function runCopy(workspaceId, workspaces, copied) {
  const copies = []
  const states = []
  const timeouts = []
  let pendingTimer = null
  const ref = { current: null }
  const window = {
    clearTimeout: () => {},
    setTimeout: (callback, delay) => {
      timeouts.push(delay)
      pendingTimer = callback
      return 1
    },
  }
  const run = new Function(
    "findWorkspace",
    "copyText",
    "setWsCopyState",
    "window",
    "wsCopyTimerRef",
    "COPY_FEEDBACK_MS",
    `${copyBlock}\nreturn copyWorkspaceRoot`
  )(
    (id) => workspaces.find((item) => item.workspace_id === id) || null,
    async (text) => {
      copies.push(text)
      return copied
    },
    (state) => states.push(state),
    window,
    ref,
    copyFeedbackMs
  )
  await run(workspaceId)
  const statesAfterCopy = [...states]
  if (pendingTimer) pendingTimer()
  return {
    copies,
    states_after_copy: statesAfterCopy,
    states_after_timeout: [...states],
    timeout_ms: timeouts.length === 1 ? timeouts[0] : null,
    timer_scheduled: ref.current,
  }
}
const copyCases = []
for (const test of [
  { workspace_id: "w1", workspaces: [demoWorkspace], copied: true },
  { workspace_id: "w1", workspaces: [demoWorkspace], copied: false },
  { workspace_id: "missing", workspaces: [demoWorkspace], copied: true },
  { workspace_id: "w1", workspaces: [{ workspace_id: "w1", name: "Blank", root_path: "" }], copied: true },
  { workspace_id: "w1", workspaces: [{ workspace_id: "w1", name: "NoRoot", root_path: null }], copied: true },
]) {
  copyCases.push({ ...test, ...(await runCopy(test.workspace_id, test.workspaces, test.copied)) })
}

// 6. The two delete confirmations: SessionTabs' handler asks the plain sentence;
//    WorkspaceManager appends `(name)`.
const confirmWith = (source, marker) => {
  const arg = confirmArgument(source, marker)
  return new Function("translate", "workspace", `return ${arg}`)(
    () => "CONFIRM",
    { name: "Demo" }
  )
}

const output = {
  _source:
    "SessionTabs.jsx (wsMenu JSX + beginWorkspaceRename/viewWorkspaceRoot/copyWorkspaceRoot/" +
    "wsCopyLabel/COPY_FEEDBACK_MS), App.jsx::deleteWorkspaceHandler and " +
    "WorkspaceManager.jsx::handleDelete evaluated over edge cases",
  menu,
  copy_labels: copyLabels,
  copy_feedback_ms: copyFeedbackMs,
  rename_cases: renameCases,
  root_view_cases: rootViewCases,
  copy_cases: copyCases,
  delete_confirm: {
    session_tabs: confirmWith(app, "const deleteWorkspaceHandler"),
    workspace_manager: confirmWith(workspaceManager, "const handleDelete"),
  },
}

writeFileSync(join(here, "workspace_menu.json"), JSON.stringify(output, null, 1), "utf8")
console.log(
  `wrote workspace_menu.json: ${menu.length} menu items, ${renameCases.length} rename, ` +
    `${rootViewCases.length} root-view, ${copyCases.length} copy cases`
)
