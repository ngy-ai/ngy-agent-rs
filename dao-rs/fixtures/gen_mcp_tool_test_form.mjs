// Evidence for the MCP tool test form: `AgentDetail.jsx`'s normalizeParameters,
// `toolMeta.js`'s initialValues/buildArguments and `ParameterInput.jsx`'s branch
// rules over representative MCP `inputSchema` documents.
//
// Run from the repository root:
//
//   node e:/projects/ngy-rust-agent/dao-rs/fixtures/gen_mcp_tool_test_form.mjs

import { readFileSync, writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(here, "..", "..")
const pyRoot = join(repoRoot, "..", "ngy-py-agent")
const admin = join(pyRoot, "web-admin", "src", "components", "admin")

const agentDetail = readFileSync(join(admin, "AgentDetail.jsx"), "utf8")
const toolMeta = readFileSync(join(admin, "toolMeta.js"), "utf8")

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

const normalize = new Function(
  "SCHEMAS",
  `
${prelude}
return SCHEMAS.map((schema) => {
  const params = normalizeParameters(schema)
  return { params, initial_values: initialValues(params) }
})
`
)

const build = new Function(
  "PARAMS",
  "VALUES",
  `
${blockFrom(toolMeta, "export function buildArguments").replace(/^export /, "")}
return buildArguments(PARAMS, VALUES)
`
)

/** The source `ParameterInput` branches, transcribed for the fixture only. */
function inputKind(param) {
  if (param.options.length > 0 || param.type === "boolean") return "select"
  if (param.type === "object" || param.type === "array") return "textarea"
  return "input"
}

function inputPlaceholder(param) {
  if (param.type === "object") return '{"key": "value"}'
  if (param.type === "array") return '["value"]'
  return param.defaultValue !== undefined ? String(param.defaultValue) : param.name
}

function inputChoices(param) {
  if (param.options.length > 0) return param.options
  if (param.type === "boolean") return ["true", "false"]
  return []
}

const schemas = [
  {
    label: "all_types",
    schema: {
      type: "object",
      properties: {
        text: { type: "string", description: "Text to echo" },
        count: { type: "integer", default: 2 },
        ratio: { type: "number", default: 0.5 },
        loud: { type: "boolean", default: false },
        mode: { type: "string", enum: ["fast", "slow"], default: "fast" },
        flags: { type: "array", enum: [1, true, "x"], default: ["a"] },
        payload: { type: "object", description: "JSON object" },
        maybe: { type: ["string", "null"], description: "Optional text" },
        untyped: {},
        nothing: { type: "null", default: null },
      },
      required: ["text", "count"],
    },
  },
  { label: "empty_schema", schema: {} },
  { label: "no_properties", schema: { type: "object", properties: {} } },
  { label: "properties_not_object", schema: { type: "object", properties: "oops" } },
  { label: "schema_not_object", schema: "oops" },
  {
    label: "required_not_array",
    schema: { type: "object", properties: { a: { type: "string" } }, required: "a" },
  },
  {
    label: "odd_types",
    schema: {
      type: "object",
      properties: {
        a: { type: 123 },
        b: { type: "" },
        c: { type: ["number", "string"] },
        d: { enum: [0, false, null] },
      },
      required: ["a", "zzz"],
    },
  },
]

const view = normalize(schemas.map((row) => row.schema))
const byLabel = new Map(schemas.map((row, index) => [row.label, { ...row, ...view[index] }]))

const outSchemas = schemas.map((row) => {
  const normalized = byLabel.get(row.label)
  return {
    label: row.label,
    schema: row.schema,
    params: normalized.params.map((param) => ({
      name: param.name,
      type: param.type,
      description: param.description,
      required: param.required,
      ...(param.defaultValue === undefined ? {} : { default_value: param.defaultValue }),
      options: param.options,
    })),
    initial_values: normalized.initial_values,
    inputs: normalized.params.map((param) => ({
      name: param.name,
      kind: inputKind(param),
      placeholder: inputPlaceholder(param),
      choices: inputChoices(param),
    })),
  }
})

const cases = []
function addCase(label, schemaLabel, values) {
  const normalized = byLabel.get(schemaLabel)
  const params = normalized.params
  const built = build(params, values)
  cases.push({
    label,
    schema: schemaLabel,
    values,
    ...(built.error ? { expected_error: built.error } : { expected_arguments: built.arguments }),
  })
}

addCase("valid all types", "all_types", {
  text: "  hello  ",
  count: "42",
  ratio: "1.5",
  loud: "true",
  mode: "slow",
  flags: '["x", 2]',
  payload: '{"a": 1}',
  maybe: "hi",
  untyped: "raw",
  nothing: "null",
})
addCase("missing required text", "all_types", { text: "   ", count: "1" })
addCase("missing required count", "all_types", { text: "hi", count: "  " })
addCase("empty optional omitted", "all_types", { text: "hi", count: "1" })
addCase("invalid number", "all_types", { text: "hi", count: "abc" })
addCase("infinity is not finite", "all_types", { text: "hi", count: "Infinity" })
addCase("hex integer", "all_types", { text: "hi", count: "0x10" })
addCase("negative zero", "all_types", { text: "hi", count: "1", ratio: "-0" })
addCase("invalid json array", "all_types", { text: "hi", count: "1", flags: "[not json" })
addCase("invalid json object", "all_types", { text: "hi", count: "1", payload: "{bad" })
addCase("boolean uppercase is false", "all_types", { text: "hi", count: "1", loud: "TRUE" })
addCase("boolean false", "all_types", { text: "hi", count: "1", loud: "false" })
addCase("json null object", "all_types", { text: "hi", count: "1", payload: "null" })
addCase("trim string values", "all_types", { text: "hi", count: "1", maybe: "  x  " })
addCase("odd types stay strings", "odd_types", {
  a: "  0  ",
  b: "true",
  c: "42",
  d: "x",
})

const output = {
  _source:
    "AgentDetail.jsx normalizeParameters, toolMeta.js initialValues/buildArguments, " +
    "and ParameterInput.jsx branch rules over representative MCP inputSchema documents",
  schema_count: outSchemas.length,
  schemas: outSchemas,
  cases,
}

writeFileSync(join(here, "mcp_tool_test_form.json"), JSON.stringify(output, null, 1), "utf8")
console.log(
  `wrote mcp_tool_test_form.json: ${output.schema_count} schemas, ${cases.length} cases`
)
