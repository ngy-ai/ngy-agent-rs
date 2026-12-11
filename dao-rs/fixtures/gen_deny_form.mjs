// Evidence for the blacklist form's two pickers, and the argument names the catalog
// has to carry for them.
//
// `DenyListManager.jsx` has two `<select>`s that the desktop form does not have as
// text fields:
//
//   * the tool, in exact-match mode, offers the registered tool names — plus the
//     value already in the box when the registry does not know it, so a hand-edited
//     file or a switch from regex to exact never loses what was typed;
//   * each argument's field offers the names the selected tool's schema declares,
//     again keeping an undeclared value visible instead of blanking it mid-edit.
//
// Neither is a column: both are `Object.keys(...)` over a schema that only the route
// answers. So the honest way to record them is to run the source's own expressions.
//
// This script cuts three pieces out of the component by text — the state block
// (`toolNames` … `parameterNames`), the `chooseTool` closure, and the inline
// `fieldChoices` ternary — and runs each in a `new Function` with the case's state
// injected. If the source renames anything it throws instead of measuring the wrong
// thing.
//
// Run from the Python repository so the relative paths resolve:
//
//   cd E:\projects\ngy-py-agent && node rust/dao-rs/fixtures/gen_deny_form.mjs
//
// Two files come out:
//   * tool_parameters.json — `Object.keys(parameters.properties)` per tool, in the
//     order node spells it. `serde_json`'s objects are sorted, so this order cannot
//     be read back from tools.json; it can only come from the script that ran it.
//   * deny_form.json — the three kinds of case the port's five functions answer.

import { readFileSync, writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(here, "..", "..") // .../ngy-rust-agent
const pyRoot = join(repoRoot, "..", "ngy-py-agent")
const admin = join(pyRoot, "web-admin", "src", "components", "admin")

const source = readFileSync(join(admin, "DenyListManager.jsx"), "utf8")
const catalog = JSON.parse(readFileSync(join(here, "tools.json"), "utf8"))
const tools = catalog.tools

/** The text between `from` and the first `to` after it, with both ends excluded. */
function slice(source, from, to) {
  const start = source.indexOf(from)
  if (start < 0) throw new Error(`not found: ${from}`)
  const end = source.indexOf(to, start + from.length)
  if (end < 0) throw new Error(`no end after ${from}`)
  return source.slice(start, end)
}

/** Replace exactly one occurrence, or say how many were found. */
function inject(text, from, to) {
  const count = text.split(from).length - 1
  if (count !== 1) throw new Error(`expected 1 of ${from}, found ${count}`)
  return text.replace(from, to)
}

const matchFixed = slice(source, "const MATCH_FIXED = ", "\n")
const matchFixedValue = new Function(`${matchFixed}\nreturn MATCH_FIXED;`)()
if (matchFixedValue !== "fixed") throw new Error(`MATCH_FIXED is ${matchFixedValue}`)

// The state block: from the tool-name list to the argument names. `pickTool` sits
// between them, which is why the cut is one piece rather than two.
const stateBlock = slice(source, "  const toolNames =", "  const chooseTool =")
if (!stateBlock.includes("const pickTool")) throw new Error("pickTool left the block")

// The closure that switches tools and drops the argument names the new tool does not
// declare. Its two setters are injected below.
const chooseToolSource = slice(source, "  const chooseTool =", "  const updateArg =")
for (const call of ["setTool(", "setArgs("]) {
  if (!chooseToolSource.includes(call)) throw new Error(`chooseTool lost ${call}`)
}

// The inline ternary inside the argument rows' JSX.
const fieldChoicesSource = slice(source, "const fieldChoices =", "\n              return (")
if (!fieldChoicesSource.includes("parameterNames")) throw new Error("fieldChoices lost its input")

/** One render of the component's derived state, for a given draft. */
function formState(tool, toolMatch) {
  return new Function(
    "tool",
    "toolMatch",
    "tools",
    `
${matchFixed}
${stateBlock}
return { toolNames, exactChoices, pickTool, selectedTool, parameterNames };
`,
  )(tool, toolMatch, tools)
}

/** `chooseTool` as it runs, with its two setters spelled the way React applies them. */
function prune(tool, fields, next) {
  return new Function(
    "tools",
    "initialTool",
    "initialFields",
    "NEXT",
    `
let tool = initialTool
let args = initialFields.map((field) => ({ field, match: "fixed", value: "" }))
const setTool = (name) => { tool = name }
const setArgs = (updater) => { args = updater(args) }
${chooseToolSource}
chooseTool(NEXT)
return { tool, fields: args.map((item) => item.field) }
`,
  )(tools, tool, fields, next)
}

/** One argument row's choices, given the tool's declared names. */
function fieldChoices(parameterNames, field) {
  return new Function(
    "parameterNames",
    "item",
    `
${fieldChoicesSource}
return fieldChoices;
`,
  )(parameterNames, { field })
}

const toolNames = tools.map((tool) => tool.name)
const declared = (name) => {
  const tool = tools.find((item) => item.name === name)
  return Object.keys(tool?.parameters?.properties || {})
}

const parameterOutput = {
  _source:
    "tools.json `parameters.properties` keys read by node, i.e. Object.keys(selectedTool?.parameters?.properties || {}) in DenyListManager.jsx",
  tools: tools.map((tool) => ({
    name: tool.name,
    parameter_names: declared(tool.name),
  })),
}

// --- parameter cases -------------------------------------------------------------
//
// Every tool in both match kinds: `pickTool` depends on the kind, while the argument
// names must *not* — the source checks `toolNames.includes(tool)` only, so a regex
// that happens to equal a registered name still offers that tool's parameters. The
// three extra drafts are the ones the two `<select>`s special-case: nothing typed, a
// pattern the registry does not know, and a pattern that is a prefix of one.

const patterns = ["", "web_", "computer_", "exec_command_"]
const parameterCases = []
for (const tool of tools) {
  for (const kind of ["fixed", "regex"]) {
    const state = formState(tool.name, kind)
    parameterCases.push({
      tool: tool.name,
      tool_match: kind,
      pick_tool: state.pickTool,
      tool_choices: state.exactChoices,
      parameter_names: state.parameterNames,
    })
  }
}
for (const pattern of patterns) {
  for (const kind of ["fixed", "regex"]) {
    const state = formState(pattern, kind)
    parameterCases.push({
      tool: pattern,
      tool_match: kind,
      pick_tool: state.pickTool,
      tool_choices: state.exactChoices,
      parameter_names: state.parameterNames,
    })
  }
}

// --- field cases -----------------------------------------------------------------
//
// Three fields per tool with parameters: every name it declares, one no tool declares
// (a value kept from an earlier draft or a hand-edited file), and the empty string.

const GHOST = "ghost_argument"
const fieldCases = []
for (const tool of tools) {
  const names = declared(tool.name)
  if (names.length === 0) continue
  for (const field of [...names, GHOST, ""]) {
    fieldCases.push({ tool: tool.name, field, field_choices: fieldChoices(names, field) })
  }
}
// The branch the source turns off entirely: no schema, no choices.
for (const tool of tools) {
  if (declared(tool.name).length > 0) continue
  fieldCases.push({ tool: tool.name, field: GHOST, field_choices: fieldChoices([], GHOST) })
}

// --- prune cases -----------------------------------------------------------------
//
// `chooseTool` clears the argument names the new tool does not declare, and — the
// branch worth pinning — leaves the rows alone when the new tool declares nothing at
// all. The starting draft mixes one declared name, one the tool does not declare and
// one empty row, so all three outcomes appear in one result.

const mixed = (name) => [...declared(name).slice(0, 1), GHOST, ""]
const firstWithParameters = tools.find((tool) => declared(tool.name).length > 0)
const firstWithout = tools.find((tool) => declared(tool.name).length === 0)

const pruneCases = []
for (const target of tools) {
  pruneCases.push({
    from_tool: firstWithParameters.name,
    fields: mixed(firstWithParameters.name),
    to_tool: target.name,
    tool_after: target.name,
    fields_after: prune(firstWithParameters.name, mixed(firstWithParameters.name), target.name).fields,
  })
}
for (const target of [firstWithout.name, firstWithParameters.name, GHOST]) {
  pruneCases.push({
    from_tool: firstWithParameters.name,
    fields: declared(firstWithParameters.name),
    to_tool: target,
    tool_after: target,
    fields_after: prune(firstWithParameters.name, declared(firstWithParameters.name), target).fields,
  })
}

const output = {
  _source:
    "web-admin/src/components/admin/DenyListManager.jsx (toolNames/exactChoices/pickTool/selectedTool/parameterNames, chooseTool, fieldChoices) evaluated by node against fixtures/tools.json",
  match_fixed: matchFixedValue,
  ghost_field: GHOST,
  tool_names: toolNames,
  parameter_cases: parameterCases,
  field_cases: fieldCases,
  prune_cases: pruneCases,
}

writeFileSync(join(here, "tool_parameters.json"), `${JSON.stringify(parameterOutput, null, 1)}\n`, "utf8")
writeFileSync(join(here, "deny_form.json"), `${JSON.stringify(output, null, 1)}\n`, "utf8")

const pickable = parameterCases.filter((entry) => entry.pick_tool).length
const pruned = pruneCases.filter((entry) => entry.fields_after.includes("")).length
console.log(
  `tools: ${tools.length}, parameters: ${parameterOutput.tools.reduce((sum, tool) => sum + tool.parameter_names.length, 0)}`,
)
console.log(
  `parameter cases: ${parameterCases.length} (${pickable} with a list), field cases: ${fieldCases.length}, prune cases: ${pruneCases.length} (${pruned} blank a row)`,
)
console.log(
  `no-parameter tool: ${firstWithout.name}; widest: ${
    tools
      .map((tool) => [tool.name, declared(tool.name).length])
      .sort((a, b) => b[1] - a[1])[0]
      .join(" ")
  }`,
)
