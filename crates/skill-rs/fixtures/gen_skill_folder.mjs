// Record the add-skill dialog's folder filter from the real React source.
//
// The desktop app has no browser FileReader/FileList, so the folder reader lives
// in Rust; the rules (which paths are read, skipped, or ignored) must stay the
// ones the original dialog applies before it posts the file list. This script
// extracts `TEXT_SUFFIXES` .. `readFileList` verbatim from AddSkillDialog.jsx,
// runs it against fake File/FileReader objects, and writes the cases.
//
// Run from the Python repository root:
//   fnm exec --using=v26.8.1 -- node rust/crates/skill-rs/fixtures/gen_skill_folder.mjs

import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"

const here = path.dirname(fileURLToPath(import.meta.url))
const sourcePath = path.resolve(
  process.cwd(),
  "web-admin/src/components/admin/AddSkillDialog.jsx",
)
const outPath = path.join(here, "skill_folder.json")
const source = fs.readFileSync(sourcePath, "utf8")
const start = source.indexOf("const TEXT_SUFFIXES")
const end = source.indexOf("/**", start)
if (start < 0 || end < 0) throw new Error("cannot locate the folder filter helpers")
const helperSource = source.slice(start, end)

globalThis.FileReader = class {
  readAsText(file) {
    this.result = Buffer.from(file.__bytes, "hex").toString("utf8")
    queueMicrotask(() => this.onload && this.onload())
  }
}

const helpers = new Function(`${helperSource}\nreturn { TEXT_SUFFIXES, isTextFile, readFileList }`)()
const { readFileList } = helpers

const utf8 = (text) => Buffer.from(text, "utf8").toString("hex")

const cases = [
  {
    label: "reads markdown and nested files, keeps text verbatim",
    top: "demo",
    files: [
      ["SKILL.md", utf8("---\nname: Demo\n---\nbody\r\n")],
      ["docs/guide.md", utf8("# guide\n")],
    ],
  },
  {
    label: "reads unicode names and content",
    top: "demo",
    files: [
      ["SKILL.md", utf8("---\nname: 中文\n---\n")],
      ["资料/说明.txt", utf8("内容\n")],
    ],
  },
  {
    label: "invalid UTF-8 bytes become replacement characters",
    top: "demo",
    files: [
      ["SKILL.md", utf8("ok\n")],
      ["notes.md", "fffe"],
    ],
  },
  {
    label: "all text suffixes and extensionless files are read",
    top: "demo",
    files: [
      ["SKILL.md", utf8("x")],
      ["a.markdown", utf8("x")],
      ["b.TXT", utf8("x")],
      ["c.json", utf8("x")],
      ["d.yaml", utf8("x")],
      ["e.YML", utf8("x")],
      ["f.csv", utf8("x")],
      ["LICENSE", utf8("x")],
      ["docs/Makefile", utf8("x")],
    ],
  },
  {
    label: "non-text files are skipped",
    top: "demo",
    files: [
      ["SKILL.md", utf8("x")],
      ["logo.png", utf8("x")],
      ["script.py", utf8("x")],
      ["docs/archive.tar.gz", utf8("x")],
    ],
  },
  {
    label: "a dotted directory makes an extensionless file non-text",
    top: "demo",
    files: [
      ["SKILL.md", utf8("x")],
      ["v1.2/Makefile", utf8("x")],
    ],
  },
  {
    label: "top-level dot paths are ignored silently",
    top: "demo",
    files: [
      ["SKILL.md", utf8("x")],
      [".hidden", utf8("x")],
      [".git/config", utf8("x")],
    ],
  },
  {
    label: "nested dot files are skipped as non-text",
    top: "demo",
    files: [
      ["SKILL.md", utf8("x")],
      ["docs/.hidden", utf8("x")],
      ["docs/ok.md", utf8("x")],
    ],
  },
  {
    label: "only top-level dot paths yields no readable files",
    top: "demo",
    files: [[".github/SKILL.md", utf8("x")]],
  },
  {
    label: "only non-text files yields no readable files",
    top: "demo",
    files: [
      ["logo.png", utf8("x")],
      ["tool.exe", utf8("x")],
    ],
  },
  {
    label: "an empty folder yields null",
    top: "demo",
    files: [],
  },
]

const results = []
for (const item of cases) {
  const list = item.files.map(([relative, bytes]) => ({
    name: relative.split("/").pop(),
    webkitRelativePath: `${item.top}/${relative}`,
    __bytes: bytes,
  }))
  let expected
  try {
    const parsed = await readFileList(list)
    if (parsed === null) {
      expected = null
    } else {
      const sortByPath = (a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0)
      expected = {
        name: parsed.name,
        files: [...parsed.files].sort(sortByPath),
        skipped: [...parsed.skipped].sort(),
      }
    }
  } catch (error) {
    expected = { error: error.message }
  }
  results.push({ ...item, expected })
}

fs.writeFileSync(outPath, `${JSON.stringify({ cases: results }, null, 2)}\n`, "utf8")
console.log(`${results.length} cases -> ${outPath}`)
