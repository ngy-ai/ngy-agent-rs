"""Generate `assets/icon.png` and `assets/icon.ico` from the web admin favicon.

The source app ships `web-admin/public/favicon.svg`: a 32×32 rounded tile with a
diagonal blue gradient and a white N-shaped mark. Pillow cannot read SVG, so this
script redraws the same geometry at high resolution (supersampled 2048²) and
downsamples to the PNG and ICO sizes the window and Windows shell need.

Run from the repository root with a Python that has Pillow and numpy:

    python tools/gen_icon.py

The generated files are committed; this script exists so the asset can be
reproduced without the source SVG.
"""

from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "assets"

# 32×32 SVG units, supersampled to 2048 px.
SUPER = 2048
SCALE = SUPER / 32.0


def segment_coverage(x, y, a, b, half_width):
    """Anti-aliased coverage of a round-capped stroke from a to b."""
    ax, ay = a
    bx, by = b
    dx, dy = bx - ax, by - ay
    length_sq = dx * dx + dy * dy
    t = np.clip(((x - ax) * dx + (y - ay) * dy) / length_sq, 0.0, 1.0)
    px = ax + t * dx
    py = ay + t * dy
    dist = np.hypot(x - px, y - py)
    return np.clip(half_width + 0.5 - dist, 0.0, 1.0)


def build_icon():
    # Pixel centres in SVG units, with the SVG's translate(4 4) applied.
    coords = (np.arange(SUPER, dtype=np.float32) + 0.5) / SCALE
    x, y = np.meshgrid(coords, coords)
    sx = x - 4.0
    sy = y - 4.0

    # Rounded tile mask (rx = 9 in the 32×32 viewBox).
    radius = 9.0
    cx = np.clip(x, radius, 32.0 - radius)
    cy = np.clip(y, radius, 32.0 - radius)
    inside = np.hypot(x - cx, y - cy) <= radius
    mask = inside.astype(np.float32)

    # Diagonal blue gradient (#3c6ad0 → #5d88ea).
    t = np.clip((x + y) / 64.0, 0.0, 1.0)
    start = np.array([60, 106, 208], dtype=np.float32)
    end = np.array([93, 136, 234], dtype=np.float32)
    rgb = start + (end - start) * t[..., None]

    # Radial sheen from the top-left (0.2, -0.1), fading by radius 0.62.
    sheen_r = np.hypot(x / 32.0 - 0.2, y / 32.0 + 0.1)
    sheen = np.clip(1.0 - sheen_r / 0.62, 0.0, 1.0) * 0.42
    rgb = rgb + (255.0 - rgb) * sheen[..., None]

    # White N-shaped mark: two verticals and a diagonal, stroke 2.6, round caps.
    half = 1.3
    left = segment_coverage(sx, sy, (5.2, 18.8), (5.2, 5.2), half)
    right = segment_coverage(sx, sy, (18.8, 18.8), (18.8, 5.2), half)
    diagonal = segment_coverage(sx, sy, (5.2, 5.2), (18.8, 18.8), half)
    # The diagonal fades from opaque white to 30% opacity along its length.
    along = np.clip((sx + sy - 10.4) / 27.2, 0.0, 1.0)
    diagonal_alpha = diagonal * (1.0 - 0.7 * along)
    mark_alpha = np.clip(left + right + diagonal_alpha, 0.0, 1.0)
    rgb = rgb * (1.0 - mark_alpha[..., None]) + 255.0 * mark_alpha[..., None]

    rgba = np.zeros((SUPER, SUPER, 4), dtype=np.uint8)
    rgba[..., :3] = np.clip(rgb, 0, 255).astype(np.uint8)
    rgba[..., 3] = (mask * 255.0).astype(np.uint8)
    image = Image.fromarray(rgba, "RGBA").resize((1024, 1024), Image.LANCZOS)
    return image


def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    icon = build_icon()
    icon.resize((256, 256), Image.LANCZOS).save(OUT_DIR / "icon.png")
    icon.resize((256, 256), Image.LANCZOS).save(
        OUT_DIR / "icon.ico",
        format="ICO",
        sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )
    print("wrote", OUT_DIR / "icon.png", "and", OUT_DIR / "icon.ico")


if __name__ == "__main__":
    main()
