// Evidence and generated data for the workspace explorer's Material file icons.
//
// The original web admin already draws the explorer with VS Code's Material Icon
// Theme: `web-admin/src/utils/fileIcons.js` owns the lookup order (exact file name,
// then the longest known extension, then the generic file / folder) against the
// curated tables in `materialIcons.json`, and `public/material-icons` holds exactly
// the SVGs those tables can return. Re-typing the tables in Rust would only measure
// our transcription, so this script does three things from the real source files:
//
//   1. evaluates the real `fileIcons.js` in node (its JSON import is replaced with
//      the parsed literal) over every mapped key plus edge cases and writes the
//      answers to `dao-rs/fixtures/material_icons.json`;
//   2. copies exactly the referenced SVGs from `public/material-icons` into
//      `assets/material-icons` in this repository;
//   3. writes the sorted lookup tables (`src/assets/material_icons/mapping.rs`) and
//      the embedded-bytes table (`src/assets/material_icons/icons.rs`).
//
// Run from the Python repository so the `rust` junction resolves everything:
//
//   cd E:\projects\ngy-py-agent && node rust/dao-rs/fixtures/gen_material_icons.mjs

import { copyFileSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"

const here = dirname(fileURLToPath(import.meta.url))
const repoRoot = join(here, "..", "..") // .../ngy-rust-agent (through the junction)
const pyRoot = join(repoRoot, "..", "ngy-py-agent")
const webAdmin = join(pyRoot, "web-admin")
const mappingFile = join(webAdmin, "src", "utils", "materialIcons.json")
const iconsSourceDir = join(webAdmin, "public", "material-icons")
const iconsSourceJs = join(webAdmin, "src", "utils", "fileIcons.js")

const mapping = JSON.parse(readFileSync(mappingFile, "utf8"))

const fallbackFile = mapping.file || "file"
const fallbackFolder = mapping.folder || "folder"
const fallbackFolderOpen = mapping.folderExpanded || "folder-open"

// Evaluate the original lookup code instead of re-implementing it. A missing import
// line or a changed export count must fail loudly, otherwise we would snapshot the
// wrong thing.
let source = readFileSync(iconsSourceJs, "utf8")
const importLine = 'import mapping from "./materialIcons.json"'
const importCount = source.split(importLine).length - 1
if (importCount !== 1) throw new Error(`expected 1 JSON import in fileIcons.js, found ${importCount}`)
source = source.replace(importLine, `const mapping = ${JSON.stringify(mapping)}`)
const exportCount = source.split("export function ").length - 1
if (exportCount !== 3) throw new Error(`expected 3 exported functions in fileIcons.js, found ${exportCount}`)
source = source.replaceAll("export function ", "function ")
/* eslint-disable no-new-func */
const { fileIconId, folderIconId, iconUrl } = new Function(
  `${source}\nreturn { fileIconId, folderIconId, iconUrl };`,
)()
if (typeof fileIconId !== "function" || typeof folderIconId !== "function" || typeof iconUrl !== "function") {
  throw new Error("fileIcons.js did not evaluate to the expected helpers")
}

const fileInputs = []
const seenFiles = new Set()
const addFile = (name) => {
  if (seenFiles.has(name)) return
  seenFiles.add(name)
  fileInputs.push(name)
}
for (const name of Object.keys(mapping.fileNames)) addFile(name)
for (const extension of Object.keys(mapping.fileExtensions)) addFile(`sample.${extension}`)
for (const name of [
  ".gitignore",
  ".env",
  ".env.local",
  ".env.example",
  "README.md",
  "README.MD",
  "AGENTS.md",
  "Dockerfile",
  "dockerfile",
  "package.json",
  "pyproject.toml",
  "requirements.txt",
  "app.test.tsx",
  "archive.tar.gz",
  "style.module.css",
  "icon.svg",
  "photo.PNG",
  "song.mp3",
  "notes.zzz",
  "no-extension",
  "",
  ".",
  "file.",
  "..env",
  "a.b.c.d",
]) addFile(name)

const folderInputs = []
const seenFolders = new Set()
const addFolder = (name) => {
  if (seenFolders.has(name)) return
  seenFolders.add(name)
  folderInputs.push(name)
}
for (const name of Object.keys(mapping.folderNames)) addFolder(name)
for (const name of Object.keys(mapping.folderNamesExpanded)) addFolder(name)
for (const name of ["SRC", "tests", "docs", ".venv", ".git", "unknown", "node_modules", "", ".", "src/child"]) {
  addFolder(name)
}

const files = fileInputs.map((name) => {
  const icon = fileIconId(name)
  return { name, icon, url: iconUrl(icon) }
})
const folders = folderInputs.map((name) => {
  const collapsed = folderIconId(name, false)
  const expanded = folderIconId(name, true)
  return {
    name,
    collapsed,
    expanded,
    collapsed_url: iconUrl(collapsed),
    expanded_url: iconUrl(expanded),
  }
})

const wanted = new Set([
  fallbackFile,
  fallbackFolder,
  fallbackFolderOpen,
  ...Object.values(mapping.fileExtensions),
  ...Object.values(mapping.fileNames),
  ...Object.values(mapping.folderNames),
  ...Object.values(mapping.folderNamesExpanded),
])
const sortedIds = [...wanted].sort()

for (const row of files) {
  if (!wanted.has(row.icon)) throw new Error(`file resolution left the mapping: ${JSON.stringify(row)}`)
}
for (const row of folders) {
  if (!wanted.has(row.collapsed) || !wanted.has(row.expanded)) {
    throw new Error(`folder resolution left the mapping: ${JSON.stringify(row)}`)
  }
}

// The copied icon set is the mapping's exact image: a missing file fails, and so
// does an extra SVG the mapping cannot ask for (that would mean the source drifted).
const sourceIcons = new Set(
  readdirSync(iconsSourceDir)
    .filter((name) => name.endsWith(".svg"))
    .map((name) => name.slice(0, -4)),
)
const missing = sortedIds.filter((id) => !sourceIcons.has(id))
const extra = [...sourceIcons].filter((id) => !wanted.has(id)).sort()
if (missing.length > 0) throw new Error(`icons missing from material-icons: ${missing.join(", ")}`)
if (extra.length > 0) throw new Error(`icons in material-icons the mapping cannot use: ${extra.join(", ")}`)

const iconsTargetDir = join(repoRoot, "assets", "material-icons")
rmSync(iconsTargetDir, { recursive: true, force: true })
mkdirSync(iconsTargetDir, { recursive: true })
for (const id of sortedIds) {
  copyFileSync(join(iconsSourceDir, `${id}.svg`), join(iconsTargetDir, `${id}.svg`))
}

const generatedDir = join(repoRoot, "src", "assets", "material_icons")
mkdirSync(generatedDir, { recursive: true })

const fixture = { files, folders, icons: sortedIds }
writeFileSync(
  join(repoRoot, "dao-rs", "fixtures", "material_icons.json"),
  `${JSON.stringify(fixture, null, 2)}\n`,
  "utf8",
)

// Rust string literals share JSON's escaping for printable ASCII, which is all the
// lookup keys and icon ids contain; reject anything else instead of emitting a file
// that only looks right.
function rs(value) {
  if (!/^[\x20-\x7e]*$/.test(value)) throw new Error(`not printable ASCII: ${JSON.stringify(value)}`)
  return JSON.stringify(value)
}

const header =
  "// Generated by `dao-rs/fixtures/gen_material_icons.mjs` — do not edit by hand.\n" +
  "// Re-run the generator from the Python repository root after changing the theme.\n\n"

function rustTable(name, table) {
  const rows = Object.entries(table)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([key, icon]) => `    (${rs(key)}, ${rs(icon)}),`)
    .join("\n")
  return `/// Sorted by key so lookups can binary-search it.\npub(crate) const ${name}: &[(&str, &str)] = &[\n${rows}\n];\n`
}

const mappingRs =
  header +
  `pub(crate) const FALLBACK_FILE: &str = ${rs(fallbackFile)};\n` +
  `pub(crate) const FALLBACK_FOLDER: &str = ${rs(fallbackFolder)};\n` +
  `pub(crate) const FALLBACK_FOLDER_OPEN: &str = ${rs(fallbackFolderOpen)};\n\n` +
  rustTable("FILE_NAME_ICONS", mapping.fileNames) +
  "\n" +
  rustTable("FILE_EXTENSION_ICONS", mapping.fileExtensions) +
  "\n" +
  rustTable("FOLDER_ICONS", mapping.folderNames) +
  "\n" +
  rustTable("FOLDER_ICONS_EXPANDED", mapping.folderNamesExpanded)
writeFileSync(join(generatedDir, "mapping.rs"), mappingRs, "utf8")

const iconRows = sortedIds.map((id) => `    ${rs(id)} => ${rs(`${id}.svg`)},`).join("\n")
const iconsRs =
  header +
  "macro_rules! material_icon_assets {\n" +
  "    ($($id:literal => $file:literal,)*) => {\n" +
  "        /// Sorted by icon id so `load` can binary-search it.\n" +
  "        pub(crate) const ICONS: &[(&str, &[u8])] = &[\n" +
  '            $(($id, include_bytes!(concat!("../../../assets/material-icons/", $file))),)*\n' +
  "        ];\n" +
  "    };\n" +
  "}\n\n" +
  "material_icon_assets! {\n" +
  `${iconRows}\n` +
  "}\n"
writeFileSync(join(generatedDir, "icons.rs"), iconsRs, "utf8")

console.log(
  `[material-icons] ${files.length} file cases, ${folders.length} folder cases, ` +
    `${sortedIds.length} icons -> assets/material-icons, mapping.rs, icons.rs`,
)
