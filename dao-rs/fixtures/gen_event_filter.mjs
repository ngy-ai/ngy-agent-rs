// Evidence for the task log's event filter and search (ADR-273).
//
// `web-admin/src/events/eventFilter.js` is plain JavaScript with no JSX: the
// category filter, the text query and the search index are answered from the
// page already loaded. The Rust port must agree on normalization, the category
// order, which payload keys are skipped, how values flatten into searchable
// text, and which events survive each filter combination.
//
// Run from anywhere with node (ESM import of the real source file):
//
//   node dao-rs/fixtures/gen_event_filter.mjs
//
// The corpus is synthetic on purpose: it covers the RAW_PAYLOAD_KEYS skip,
// arrays/numbers/booleans, Chinese text, case folding and unknown categories,
// none of which the live database may hold in one task.

import { writeFileSync } from "node:fs"
import { fileURLToPath, pathToFileURL } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const pyRoot = join(here, "..", "..", "..", "ngy-py-agent")
const source = join(pyRoot, "web-admin", "src", "events", "eventFilter.js")
const mod = await import(pathToFileURL(source).href)

const events = [
  {
    event_id: "e1",
    title: "Final answer",
    category: "llm_response",
    data: {
      response: "Hello 世界",
      raw_response: { secret: "should-not-index" },
      usage: { total_tokens: 42 },
    },
  },
  {
    event_id: "e2",
    title: "Read file",
    category: "tool_call",
    data: {
      tool: "read_file",
      arguments: { path: "src/main.rs", line: 12, ok: true, items: ["a", "b"] },
    },
  },
  {
    event_id: "e3",
    title: "Output",
    category: "Tool_Result",
    data: { content: "第一行\n第二行", nested: { deep: [1, { flag: false }] } },
  },
  { event_id: "e4", title: "Untitled", category: "", data: null },
  { event_id: "e5", title: "Z", category: "custom_z", data: "plain string" },
  { event_id: "e6", title: "A", category: "custom_a", data: [] },
  {
    event_id: "e7",
    title: "Request",
    category: "llm_request",
    data: {
      request: { messages: ["secret-request"] },
      request_payload: "x",
      note: "visible",
    },
  },
  {
    event_id: "e8",
    title: "Run",
    category: "exec",
    data: { command: "echo hi", exit_code: 0 },
  },
]

const normalizeInputs = ["llm_request", "LLM_REQUEST", "  Tool_Call  ", "", null, "Custom"]
const queryInputs = ["  Hello  ", "", "  ", "中文"]

const index = mod.buildEventSearchIndex(events)
const indexObject = {}
for (const event of events) {
  indexObject[event.event_id] = index.get(event.event_id)
}

const filterCases = [
  { categories: [], query: "" },
  { categories: ["tool_call"], query: "" },
  { categories: ["llm_response", "exec"], query: "42" },
  { categories: [], query: "secret" },
  { categories: [], query: "visible" },
  { categories: [], query: "TOOL_CALL" },
  { categories: ["unknown"], query: "" },
  { categories: ["tool_result"], query: "第二行" },
  { categories: [], query: "  HELLO  " },
  { categories: [], query: "  WORLD  " },
  { categories: ["custom_a", "custom_z"], query: "" },
  { categories: ["exec"], query: "echo" },
  { categories: ["llm_request"], query: "secret-request" },
]

const filter = filterCases.map((item) => ({
  categories: item.categories,
  query: item.query,
  ids: mod
    .filterEvents(events, { categories: new Set(item.categories), query: item.query }, index)
    .map((event) => event.event_id),
}))

const output = {
  events,
  normalize_category: normalizeInputs.map((input) => ({
    input,
    expected: mod.normalizeCategory(input),
  })),
  normalize_query: queryInputs.map((input) => ({
    input,
    expected: mod.normalizeQuery(input),
  })),
  categories: mod.collectEventCategories(events),
  index: indexObject,
  filter,
}

writeFileSync(
  join(here, "event_filter.json"),
  `${JSON.stringify(output, null, 1)}\n`,
  "utf8",
)
console.log("wrote event_filter.json")
