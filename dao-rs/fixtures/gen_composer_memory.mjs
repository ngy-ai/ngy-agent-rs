// Evidence for the composer's draft and model memory (ADR-276).
//
// `web-admin/src/utils/composerDraft.js` and `composerModelMemory.js` are plain
// ESM modules that read `window.localStorage`. The Rust port keeps the same
// semantics in a JSON file beside `ui.json`; this script runs the real modules
// against a fake `localStorage` and records what they store and return.
//
// `composerDraft.js` imports `./composerBlocks` without an extension, which
// Node's ESM loader rejects; the two files are copied to a temp directory with
// only that specifier given its `.js` suffix, so the code under test is the
// source text itself.
//
// Run from anywhere with node:
//
//   node dao-rs/fixtures/gen_composer_memory.mjs

import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { fileURLToPath, pathToFileURL } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))
const pyRoot = join(here, "..", "..", "..", "ngy-py-agent")
const utils = join(pyRoot, "web-admin", "src", "utils")

const stage = mkdtempSync(join(tmpdir(), "ngy-composer-"))
try {
  writeFileSync(
    join(stage, "composerBlocks.js"),
    readFileSync(join(utils, "composerBlocks.js"), "utf8"),
  )
  const draftSource = readFileSync(join(utils, "composerDraft.js"), "utf8").replace(
    'from "./composerBlocks"',
    'from "./composerBlocks.js"',
  )
  writeFileSync(join(stage, "composerDraft.js"), draftSource)
  writeFileSync(
    join(stage, "composerModelMemory.js"),
    readFileSync(join(utils, "composerModelMemory.js"), "utf8"),
  )

  const store = new Map()
  globalThis.window = {
    localStorage: {
      getItem: (key) => (store.has(key) ? store.get(key) : null),
      setItem: (key, value) => store.set(key, String(value)),
      removeItem: (key) => store.delete(key),
    },
  }

  const draft = await import(pathToFileURL(join(stage, "composerDraft.js")).href)
  const memory = await import(pathToFileURL(join(stage, "composerModelMemory.js")).href)
  const blocks = await import(pathToFileURL(join(stage, "composerBlocks.js")).href)

  const reset = (entries = {}) => {
    store.clear()
    for (const [key, value] of Object.entries(entries)) store.set(key, value)
  }
  const snapshot = () => Object.fromEntries([...store.entries()].sort())

  const keys = {
    draft: draft.composerDraftKey("s-1"),
    sessionModel: memory.sessionModelKey("s-1"),
    workspaceModel: memory.workspaceModelKey("w-1"),
  }

  const hasContent = [
    { draft: { text: "hi", blocks: [] }, expected: blocks.hasComposerContent({ text: "hi", blocks: [] }) },
    { draft: { text: "  \n ", blocks: [] }, expected: blocks.hasComposerContent({ text: "  \n ", blocks: [] }) },
    {
      draft: { text: "", blocks: [{ path: "a.rs", from: 1, to: 2, text: "x" }] },
      expected: blocks.hasComposerContent({
        text: "",
        blocks: [{ path: "a.rs", from: 1, to: 2, text: "x" }],
      }),
    },
    { draft: null, expected: blocks.hasComposerContent(null) },
  ]

  const saveCases = [
    { name: "text", draft: { text: "hello", blocks: [] } },
    { name: "blank", draft: { text: "  \n ", blocks: [] } },
    {
      name: "text and block",
      draft: {
        text: "q",
        blocks: [{ id: "ignored", path: "src/a.rs", from: 2, to: 5, text: "code" }],
      },
    },
    { name: "block only", draft: { text: "", blocks: [{ path: "b.rs", from: 0, to: 0, text: "" }] } },
  ]
  const save = saveCases.map((item) => {
    reset()
    draft.saveComposerDraft("s-1", item.draft)
    return {
      name: item.name,
      draft: item.draft,
      stored: store.has(keys.draft) ? store.get(keys.draft) : null,
    }
  })

  const loadCases = [
    {
      name: "shaped",
      stored:
        '{"text":"hi","blocks":[{"id":"b","path":"src/a.rs","from":2,"to":5,"text":"code"},{"path":""},{"path":"b.rs","from":"7","to":"3","text":5}]}',
    },
    { name: "legacy text", stored: "legacy prompt" },
    { name: "json string", stored: '"quoted legacy"' },
    { name: "json array", stored: "[1,2]" },
    { name: "corrupt json", stored: "{bad json" },
    { name: "empty", stored: null },
    {
      name: "legacy reference block",
      stored: "src/a.rs:2-4\n```\nlet x = 1;\n```\n\nplease explain",
    },
  ]
  const load = loadCases.map((item) => {
    reset(item.stored === null ? {} : { [keys.draft]: item.stored })
    return {
      name: item.name,
      stored: item.stored,
      expected: draft.loadComposerDraft("s-1"),
    }
  })

  const modelMemory = [
    { name: "nothing", stored: {}, session: "s-1", workspace: "w-1" },
    {
      name: "session wins",
      stored: {
        "web-admin.composerModel.session.s-1": "m-session",
        "web-admin.composerModel.workspace.w-1": "m-workspace",
      },
      session: "s-1",
      workspace: "w-1",
    },
    {
      name: "workspace fallback",
      stored: { "web-admin.composerModel.workspace.w-1": "m-workspace" },
      session: "s-2",
      workspace: "w-1",
    },
    {
      name: "session only",
      stored: { "web-admin.composerModel.session.s-1": "m-session" },
      session: "s-1",
      workspace: "w-2",
    },
    { name: "empty session", stored: {}, session: "", workspace: "w-1" },
  ].map((item) => {
    reset(item.stored)
    return {
      ...item,
      expected: memory.loadRememberedModel(item.session, item.workspace),
    }
  })

  const saveModel = [
    { name: "pick", stored: {}, session: "s-1", workspace: "w-1", model: "m-1" },
    {
      name: "clear",
      stored: {
        "web-admin.composerModel.session.s-1": "m-1",
        "web-admin.composerModel.workspace.w-1": "m-1",
      },
      session: "s-1",
      workspace: "w-1",
      model: "",
    },
    {
      name: "workspace only",
      stored: { "web-admin.composerModel.workspace.w-1": "m-1" },
      session: "",
      workspace: "w-1",
      model: "m-2",
    },
  ].map((item) => {
    reset(item.stored)
    memory.saveRememberedModel(item.session, item.workspace, item.model)
    return { ...item, expectedStored: snapshot() }
  })

  const resolveModel = [
    { models: [], remembered: "m-1" },
    { models: ["m-1", "m-2"], remembered: "m-2" },
    { models: ["m-1", "m-2"], remembered: "gone" },
    { models: ["m-1"], remembered: "" },
  ].map((item) => ({
    ...item,
    expected: memory.resolveModelId(
      item.models.map((model_id) => ({ model_id })),
      item.remembered,
    ),
  }))

  writeFileSync(
    join(here, "composer_memory.json"),
    `${JSON.stringify({ keys, hasContent, save, load, modelMemory, saveModel, resolveModel }, null, 1)}\n`,
    "utf8",
  )
  console.log("wrote composer_memory.json")
} finally {
  rmSync(stage, { recursive: true, force: true })
}
