// Evidence for the tool test form: schema normalization, starting values,
// argument conversion and input kinds from the web admin's own code.
//
// `ToolDetailDialog.jsx` runs `normalizeParameters` -> `initialValues` ->
// `ParameterInput` -> `buildArguments` before posting. This fixture evaluates the
// source functions (extracted from `AgentDetail.jsx` and `toolMeta.js`) over the
// real registry rows in `tools.json`, so the Rust port is compared with the real
// rules instead of a second reading of them.
//
// Run from the repository root:
//
//   node e:/projects/ngy-rust-agent/dao-rs/fixtures/gen_tool_test_form.mjs

import { readFileSync, writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(here, "..", "..") // .../ngy-rust-agent
const pyRoot = join(repoRoot, "..", "ngy-py-agent")
const admin = join(pyRoot, "web-admin", "src", "components", "admin")

const agentDetail = readFileSync(join(admin, "AgentDetail.jsx"), "utf8")
const toolMeta = readFileSync(join(admin, "toolMeta.js"), "utf8")
const catalog = JSON.parse(readFileSync(join(here, "tools.json"), "utf8"))
// `dump_tools.py` renamed `description`, but the normalized functions only read
// `parameters`; keeping the route shape means no accidental field differences.
const tools = catalog.tools.map((tool) => ({ ...tool, description: tool.description_en }))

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

const prelude = [
  blockFrom(agentDetail, "export function normalizeParameters").replace(/^export /, ""),
  blockFrom(toolMeta, "export function initialValues").replace(/^export /, ""),
  blockFrom(toolMeta, "export function buildArguments").replace(/^export /, ""),
].join("\n")

const sourceRules = new Function(
  "TOOLS",
  `
${prelude}
return TOOLS.map((tool) => {
  const params = normalizeParameters(tool.parameters)
  return { name: tool.name, params, initial_values: initialValues(params) }
})
`
)

const view = sourceRules(tools)
const byName = new Map(view.map((row) => [row.name, row]))
const rawByName = new Map(tools.map((tool) => [tool.name, tool]))

/** The source `ParameterInput` branches, transcribed for the fixture only. */
function inputKind(param) {
  if (param.options.length > 0 || param.type === "boolean") return "select"
  if (param.type === "object" || param.type === "array") return "textarea"
  return "input"
}

function inputPlaceholder(param) {
  if (param.type === "object" || param.type === "array") {
    return param.type === "array" ? '["value"]' : '{"key": "value"}'
  }
  return param.defaultValue !== undefined ? String(param.defaultValue) : param.name
}

function valuesFor(toolName, overrides) {
  return { ...byName.get(toolName).initial_values, ...overrides }
}

const build = new Function(
  "PARAMS",
  "VALUES",
  `
${blockFrom(toolMeta, "export function buildArguments").replace(/^export /, "")}
return buildArguments(PARAMS, VALUES)
`
)

const cases = []
function addCase(label, toolName, overrides) {
  const row = byName.get(toolName)
  const params = row.params
  const values = valuesFor(toolName, overrides)
  const built = build(params, values)
  cases.push({
    label,
    tool: toolName,
    values,
    ...(built.error ? { expected_error: built.error } : { expected_arguments: built.arguments }),
  })
}

// Defaults / normal valid / missing / trimming / numeric / JSON / boolean paths.
addCase("read_file defaults and strings", "read_file", {
  file_path: "  README.md  ",
  encoding: "utf-8",
})
addCase("read_file missing required", "read_file", { file_path: "   ", encoding: "utf-8" })
addCase("read_file integer and optional", "read_file", {
  file_path: "a.txt",
  encoding: "utf-8",
  offset: "42",
  limit: " 7 ",
})
addCase("read_file float number", "read_file", {
  file_path: "a.txt",
  encoding: "utf-8",
  offset: "1.5",
})
addCase("read_file hex integer", "read_file", {
  file_path: "a.txt",
  encoding: "utf-8",
  offset: "0x10",
})
addCase("read_file binary integer", "read_file", {
  file_path: "a.txt",
  encoding: "utf-8",
  offset: "0b101",
})
addCase("read_file exponent integer", "read_file", {
  file_path: "a.txt",
  encoding: "utf-8",
  offset: "1e3",
})
addCase("read_file negative zero", "read_file", {
  file_path: "a.txt",
  encoding: "utf-8",
  offset: "-0",
})
addCase("read_file invalid number", "read_file", {
  file_path: "a.txt",
  encoding: "utf-8",
  offset: "not-a-number",
})
addCase("read_file infinity is not finite", "read_file", {
  file_path: "a.txt",
  encoding: "utf-8",
  offset: "Infinity",
})
addCase("read_file empty optional omitted", "read_file", {
  file_path: "a.txt",
  encoding: "utf-8",
  offset: "",
  limit: "   ",
})
addCase("grep booleans", "grep", {
  pattern: "needle",
  case_insensitive: "true",
  multiline: "false",
  line_numbers: "TRUE",
})
addCase("grep default select output mode", "grep", {
  pattern: "needle",
  output_mode: "content",
  context: "2",
})
addCase("grep invalid enum-free optional value passes", "grep", {
  pattern: "needle",
  output_mode: "not-an-enum",
})
addCase("todo_write array", "todo_write", {
  todos: ' [{"content":"do it","status":"pending"}] ',
})
addCase("todo_write invalid json", "todo_write", { todos: "[not json" })
addCase("workflow object", "workflow", {
  name: "review-changes",
  args: '{"base":"main","strict":true}',
})
addCase("workflow invalid json", "workflow", { args: '{"base":' })
addCase("web_browser default action", "web_browser", { url: "https://example.com" })
addCase("computer_observe default boolean", "computer_observe", {
  action: "list_apps",
})
addCase("computer_observe false boolean override", "computer_observe", {
  action: "list_apps",
  screenshot: "false",
})
addCase("task_list takes no arguments", "task_list", {})
addCase("memory_save enum select and missing", "memory_save", {
  name: "n",
  type: "project",
  scope: "current_task",
})
addCase("memory_save missing required type", "memory_save", { name: "n" })

const outTools = view.map((row) => ({
  name: row.name,
  params: row.params.map((param) => ({
    name: param.name,
    type: param.type,
    required: param.required,
    default_value: param.defaultValue === undefined || param.defaultValue === null
      ? null
      : typeof param.defaultValue === "object"
        ? JSON.stringify(param.defaultValue)
        : String(param.defaultValue),
    options: param.options,
    input: inputKind(param),
    placeholder: inputPlaceholder(param),
  })),
  initial_values: row.initial_values,
}))

const output = {
  _source:
    "fixtures/tools.json evaluated by AgentDetail.jsx's normalizeParameters and " +
    "toolMeta.js's initialValues/buildArguments, plus ParameterInput.jsx's branch rules",
  tool_count: outTools.length,
  param_total: outTools.reduce((sum, tool) => sum + tool.params.length, 0),
  tools: outTools,
  cases,
}

writeFileSync(join(here, "tool_test_form.json"), JSON.stringify(output, null, 1), "utf8")
console.log(
  `wrote tool_test_form.json: ${output.tool_count} tools, ${output.param_total} params, ` +
    `${cases.length} cases`
)
