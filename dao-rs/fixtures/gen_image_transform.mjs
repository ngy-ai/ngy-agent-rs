// Evidence for the image viewer's rotate / flip transforms (ADR-278).
//
// The source `ImagePreview.jsx` applies `transform: rotate(θdeg)
// scale(flipX ? -1 : 1, flipY ? -1 : 1)` in CSS, so the CSS Transforms matrix
// order (scale first, then rotate clockwise in screen coordinates) is the
// oracle. This script applies that matrix to the centres of a 2×2 labelled
// image and records where every pixel lands, plus the swapped dimensions of a
// 2×3 image.
//
// Run from anywhere with node:
//
//   node dao-rs/fixtures/gen_image_transform.mjs

import { writeFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

const here = dirname(fileURLToPath(import.meta.url))

const source = [
  ["A", "B"],
  ["C", "D"],
]

function transformGrid(rotation, flipX, flipY) {
  const out = [
    ["", ""],
    ["", ""],
  ]
  const radians = (rotation * Math.PI) / 180
  const cos = Math.round(Math.cos(radians))
  const sin = Math.round(Math.sin(radians))
  for (let row = 0; row < 2; row += 1) {
    for (let col = 0; col < 2; col += 1) {
      // CSS `rotate(θ) scale(sx, sy)`: scale is applied first, then rotate.
      let dx = (col + 0.5 - 1) * (flipX ? -1 : 1)
      let dy = (row + 0.5 - 1) * (flipY ? -1 : 1)
      const x = dx * cos - dy * sin
      const y = dx * sin + dy * cos
      const destCol = Math.min(1, Math.max(0, Math.floor(x + 1)))
      const destRow = Math.min(1, Math.max(0, Math.floor(y + 1)))
      out[destRow][destCol] = source[row][col]
    }
  }
  return out
}

const cases = [
  { rotation: 0, flipX: false, flipY: false },
  { rotation: 90, flipX: false, flipY: false },
  { rotation: 180, flipX: false, flipY: false },
  { rotation: 270, flipX: false, flipY: false },
  { rotation: 0, flipX: true, flipY: false },
  { rotation: 0, flipX: false, flipY: true },
  { rotation: 0, flipX: true, flipY: true },
  { rotation: 90, flipX: true, flipY: false },
  { rotation: 90, flipX: false, flipY: true },
  { rotation: 180, flipX: true, flipY: false },
  { rotation: 270, flipX: true, flipY: true },
]

const transforms = cases.map((item) => ({
  ...item,
  grid: transformGrid(item.rotation, item.flipX, item.flipY),
}))

const dimensions = [0, 90, 180, 270].map((rotation) => ({
  width: 2,
  height: 3,
  rotation,
  expected: rotation % 180 === 0 ? [2, 3] : [3, 2],
}))

writeFileSync(
  join(here, "image_transform.json"),
  `${JSON.stringify({ source, transforms, dimensions }, null, 1)}\n`,
  "utf8",
)
console.log("wrote image_transform.json")
