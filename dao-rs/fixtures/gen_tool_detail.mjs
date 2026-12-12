// Evidence for the tool detail view: what the source's dialog says about one tool
// when nothing is executed.
//
// `ToolDetailDialog` is two halves. The bottom half is a test form (`ParameterInput`
// + `buildArguments` + `POST /api/tools/{name}/test`) and needs a tool runtime this
// port does not have. The top half is read-only, and it is the half a reader needs
// in order to tell tools apart at all:
//
//   * `ToolMeta` — permission gate, the answers a confirmation may offer, the
//     implementing file, whether the gate previews, and who may call it;
//   * `ToolDescription` — one language at a time, the page's toggle deciding which;
//   * `ParamSchema` per argument — name, type, the required badge, and the
//     description in that same language.
//
// Every one of those texts is a function of data this port either has or is about to
// carry, so the fixture records them by running the source's own expressions:
//
//   normalizeParameters   (AgentDetail.jsx)  schema -> {name, type, description, required, …}
//   ParamSchema's consts  (AgentDetail.jsx)  the per-argument description rule
//   ToolDescription       (ToolDetailBody.jsx) the dialog's description rule
//   permissionLabel / scopeSummary / localizedText  (toolMeta.js)
//
// The rows are `tools.json`'s — `GET /api/tools` on a copy of the real database,
// the same rows the catalog constant is generated from — so nothing here invents a
// tool.
//
// Run from the Python repository root:
//
//   cd E:\projects\ngy-py-agent && node rust/dao-rs/fixtures/gen_tool_detail.mjs

import { readFileSync, writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(here, "..", "..") // .../ngy-rust-agent
const pyRoot = join(repoRoot, "..", "ngy-py-agent")
const admin = join(pyRoot, "web-admin", "src", "components", "admin")

const agentDetail = readFileSync(join(admin, "AgentDetail.jsx"), "utf8")
const toolDetailBody = readFileSync(join(admin, "ToolDetailBody.jsx"), "utf8")
const toolMeta = readFileSync(join(admin, "toolMeta.js"), "utf8")
const locale = JSON.parse(
  readFileSync(join(pyRoot, "web-admin", "src", "locales", "zh-CN.json"), "utf8")
)
const catalog = JSON.parse(readFileSync(join(here, "tools.json"), "utf8"))
// `dump_tools.py` renames the route's `description` to `description_en` so the two
// languages sit side by side; the source expressions read `tool.description`, so the
// row has to be put back in the route's shape before they run.
const tools = catalog.tools.map((tool) => ({ ...tool, description: tool.description_en }))

const LOCALE_TAG = "zh-CN"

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

/** Replace exactly one occurrence, or say how many were found. */
function once(text, from, to) {
  const count = text.split(from).length - 1
  if (count !== 1) throw new Error(`expected 1 of ${from}, found ${count}`)
  return text.replace(from, to)
}

/** One `const name = …` line out of a function body, semicolon-free. */
function constLine(source, name) {
  const pattern = new RegExp(`^\\s*const ${name} = .*$`, "m")
  const match = source.match(pattern)
  if (!match) throw new Error(`no const ${name}`)
  return match[0].trim().replace(/;$/, "")
}

const prelude = [
  blockFrom(toolMeta, "const PERMISSION_LABEL_KEYS"),
  blockFrom(toolMeta, "const SCOPE_LABEL_KEYS"),
  blockFrom(toolMeta, "export function permissionLabel").replace(/^export /, ""),
  blockFrom(toolMeta, "export function scopeSummary").replace(/^export /, ""),
  blockFrom(toolMeta, "export function localizedText").replace(/^export /, ""),
  blockFrom(agentDetail, "export function normalizeParameters").replace(/^export /, ""),
].join("\n")

// `ParamSchema` decides one argument's text; the whole JSX is not needed, only the
// two consts and the ternary that picks between them. Read from the file rather than
// from the function block: the first `{` after the name is the destructured props,
// so counting braces from there stops before the body.
const paramTernary = agentDetail.match(/\{([^{}<]*bilingual \|\| !localized[^{}<]*)\}/)
if (!paramTernary) throw new Error("no ternary in ParamSchema")
const paramText = new Function(
  "param",
  "translatedDescription",
  "bilingual",
  "translate",
  `
${constLine(agentDetail, "english")}
${constLine(agentDetail, "localized")}
return ${paramTernary[1]};
`
)

// The dialog's description switch: the translation replaces the English text unless
// the page's toggle asks for English, and a locale without one only ever has English.
// Three unique `const`s in that file, so they are read from it by name.
const descriptionText = new Function(
  "tool",
  "translation",
  "showEnglish",
  "translate",
  `
${constLine(toolDetailBody, "localized")}
${constLine(toolDetailBody, "english")}
${constLine(toolDetailBody, "text")}
return text;
`
)

const translate = (key) => locale[key] ?? key
const view = new Function(
  "ROWS",
  "LOCALE",
  "TRANSLATE",
  "DESCRIBE",
  "PARAM_TEXT",
  `
const locale = LOCALE;
const translate = TRANSLATE;
const descriptionText = DESCRIBE;
const paramText = PARAM_TEXT;
${prelude}
return ROWS.map((tool) => {
  const params = normalizeParameters(tool.parameters)
  const translation = localizedText(tool, locale)
  const hasSchema = Boolean(tool.parameters) && Object.keys(tool.parameters).length > 0
  const translatedParams = translation?.parameters || {}
  return {
    name: tool.name,
    permission: permissionLabel(tool.permission, translate),
    scopes: scopeSummary(tool, translate),
    preview: tool.has_preview ? translate("yes") : translate("no"),
    source: tool.source || "-",
    description_english: tool.description || translate("agentToolNoDescription"),
    has_translation: Boolean(translation?.description),
    description_zh: descriptionText(tool, translation, false, translate),
    description_en: descriptionText(tool, translation, true, translate),
    params: params.map((param) => ({
      name: param.name,
      type: param.type,
      description: param.description,
      required: param.required,
      has_translation: Boolean(translatedParams[param.name]),
      shown_zh: paramText(param, translatedParams[param.name], false, translate),
      shown_en: paramText(param, translatedParams[param.name], true, translate),
    })),
    // ToolDetailBody prints the raw schema when a tool declares one but has no
    // properties to lay out; null is the other branch ("no parameters at all").
    empty_schema: hasSchema && params.length === 0 ? JSON.stringify(tool.parameters, null, 2) : null,
  }
});
`
)(tools, LOCALE_TAG, translate, descriptionText, paramText)

const paramTotal = view.reduce((sum, row) => sum + row.params.length, 0)
const translatedParamTotal = view.reduce(
  (sum, row) => sum + row.params.filter((param) => param.has_translation).length,
  0
)
const types = [...new Set(view.flatMap((row) => row.params.map((param) => param.type)))].sort()
const emptySchemas = view.filter((row) => row.empty_schema !== null).map((row) => row.name)

const output = {
  _source:
    "fixtures/tools.json (GET /api/tools on a copy of monitor_tasks.db) evaluated by " +
    "AgentDetail.jsx's normalizeParameters + ParamSchema, ToolDetailBody.jsx's " +
    "ToolDescription and toolMeta.js's permissionLabel/scopeSummary/localizedText, " +
    "with web-admin/src/locales/zh-CN.json",
  locale_tag: LOCALE_TAG,
  param_total: paramTotal,
  translated_param_total: translatedParamTotal,
  types,
  empty_schema_tools: emptySchemas,
  cases: view,
}

writeFileSync(join(here, "tool_detail.json"), JSON.stringify(output, null, 1), "utf8")
console.log(
  `wrote tool_detail.json: ${view.length} tools, ${paramTotal} params ` +
    `(${translatedParamTotal} translated), types ${types.join(", ")}, ` +
    `empty schema ${emptySchemas.join(", ") || "-"}`
)
