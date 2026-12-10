#!/usr/bin/env python
"""Build the G Harness brand master from the user-supplied artwork.

Input : assets/logo-source.jpg  (calligraphic G on a warm squircle, black corners)
Output: assets/icon-master.png  (1024x1024 RGBA, transparent outside the squircle)
        src/assets/logo.png     (256x256 RGBA, in-app mark)
        public/favicon.png      (256x256 RGBA)

The JPG is unusable as a direct key: the squircle is surrounded by a black frame,
the frame fades into a ~205-grey rim, and the glyph is the same ink as the frame.
Three independent extractions keep the regions apart:

* silhouette - the paper is the largest connected light region; holes are filled,
                which recovers the letter cut out of it. The result never depends
                on the value of a corner pixel (the old flood-fill did, and it
                silently degraded to "whole canvas" when that pixel was grey).
* paper      - a per-row median of the eroded interior, least-squares fitted per
                channel. The source has a vertical vignette, so a hardcoded ramp
                misclassifies the lower rows as ink.
* glyph      - coverage (paper(y) - lum) / (paper(y) - ink) is kept only inside the
                single largest ink component, and only where the silhouette is
                eroded by RIM px. Both guards are asserted numerically, so rim or
                vignette leakage fails the build instead of tinting the icon edge.

The squircle is re-rendered as a superellipse, sampled 4x and box-downsampled:
that yields exact 16-level antialiasing and drops the JPG's rim band.

Run: python scripts/make-icon-master.py
"""

from pathlib import Path

import numpy as np
from PIL import Image
from scipy import ndimage

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "assets" / "logo-source.jpg"
MASTER = ROOT / "assets" / "icon-master.png"
WEB = ROOT / "src" / "assets" / "logo.png"
FAVICON = ROOT / "public" / "favicon.png"

CANVAS = 1024
INSET = 62  # floating mark: the squircle is 900 px inside a 1024 px canvas
SQUIRCLE = CANVAS - 2 * INSET
EXPONENT = 4.5  # corner curvature of the source squircle
SUPERSAMPLE = 4
RIM = 16  # px of source silhouette ignored: the JPG's grey rim band
LIGHT = 128  # ink/paper split used only to find the silhouette

source = Image.open(SOURCE).convert("RGB")
rgb = np.asarray(source).astype(np.float32)
lum = rgb.mean(axis=2)
height, width = lum.shape
if (height, width) != (CANVAS, CANVAS):
    raise SystemExit(f"unexpected source size {width}x{height}, expected {CANVAS}x{CANVAS}")

# --- silhouette: largest light component, holes filled -------------------------
paperish = lum >= LIGHT
labels, count = ndimage.label(paperish)
if count == 0:
    raise SystemExit("no paper region found in the source")
sizes = ndimage.sum(paperish, labels, range(1, count + 1))
silhouette = ndimage.binary_fill_holes(labels == 1 + int(np.argmax(sizes)))
corners_inside = [
    bool(silhouette[y, x]) for y, x in ((0, 0), (0, CANVAS - 1), (CANVAS - 1, 0), (CANVAS - 1, CANVAS - 1))
]
if any(corners_inside):
    raise SystemExit(f"frame corners are inside the silhouette: {corners_inside}")
silhouette_share = silhouette.sum() / silhouette.size
if not 0.85 <= silhouette_share <= 0.99:
    raise SystemExit(f"implausible silhouette area {silhouette_share:.3f} of the canvas")
rows, cols = np.nonzero(silhouette)
print(
    f"silhouette {silhouette_share:.3f} of canvas, "
    f"bbox x={cols.min()}..{cols.max()} y={rows.min()}..{rows.max()}"
)

# --- glyph component: the one ink blob well inside the silhouette --------------
interior = ndimage.binary_erosion(silhouette, iterations=RIM)
ink = (lum < LIGHT) & interior
ink_labels, ink_count = ndimage.label(ink)
if ink_count == 0:
    raise SystemExit("no ink component inside the silhouette")
ink_sizes = ndimage.sum(ink, ink_labels, range(1, ink_count + 1))
glyph = ink_labels == 1 + int(np.argmax(ink_sizes))
stray = int(ink.sum() - glyph.sum())
if stray > 0:
    raise SystemExit(f"{stray} ink pixels outside the single glyph component")
grows, gcols = np.nonzero(glyph)
print(
    f"glyph {int(glyph.sum())} px, "
    f"bbox x={gcols.min()}..{gcols.max()} y={grows.min()}..{grows.max()}"
)

# --- paper model: per-row median of the eroded interior, per-channel fit -------
blank = interior & ~ndimage.binary_dilation(glyph, iterations=25)
blank_rows = np.array([y for y in range(CANVAS) if blank[y].sum() >= 64], dtype=np.float32)
if blank_rows.size < 800:
    raise SystemExit(f"only {blank_rows.size} rows have enough blank pixels to measure paper")
paper = np.array([np.median(lum[int(y)][blank[int(y)]]) for y in blank_rows], dtype=np.float32)
paper_fit = np.polyfit(blank_rows, paper, 2)
residual = float(np.abs(paper - np.polyval(paper_fit, blank_rows)).max())
if residual > 1.0:
    raise SystemExit(f"paper is not a smooth vertical ramp (max residual {residual:.2f})")
print(
    f"paper {float(np.polyval(paper_fit, INSET)):.1f} -> "
    f"{float(np.polyval(paper_fit, INSET + SQUIRCLE)):.1f} "
    f"(max residual {residual:.2f} over {blank_rows.size} rows)"
)

paper_rgb_y = np.empty((CANVAS, 3), dtype=np.float32)
y_index = np.arange(CANVAS, dtype=np.float32)
for channel in range(3):
    values = np.array(
        [np.median(rgb[int(y)][:, channel][blank[int(y)]]) for y in blank_rows], dtype=np.float32
    )
    channel_fit = np.polyfit(blank_rows, values, 2)
    paper_rgb_y[:, channel] = np.polyval(channel_fit, y_index)
    if np.abs(values - np.polyval(channel_fit, blank_rows)).max() > 1.0:
        raise SystemExit(f"channel {channel} paper is not a smooth vertical ramp")
print(
    f"paper rgb top={np.round(paper_rgb_y[INSET], 1).tolist()} "
    f"bottom={np.round(paper_rgb_y[INSET + SQUIRCLE - 1], 1).tolist()}"
)

# --- ink colour and glyph coverage --------------------------------------------
ink_rgb = np.array([np.median(rgb[glyph][:, channel]) for channel in range(3)], dtype=np.float32)
if ink_rgb.max() > 40:
    raise SystemExit(f"glyph is not ink dark: {ink_rgb.tolist()}")
print(f"ink rgb={np.round(ink_rgb, 1).tolist()}")

paper_lum_y = paper_rgb_y.mean(axis=1)
coverage = (paper_lum_y[:, None] - lum) / (paper_lum_y[:, None] - ink_rgb.mean())
matte = np.clip(coverage, 0.0, 1.0)
near_glyph = ndimage.binary_dilation(glyph, iterations=3)
matte = np.where(near_glyph, matte, 0.0)
leak = float(matte[interior & ~near_glyph].sum())
if leak != 0.0:
    raise SystemExit(f"glyph matte leaked {leak:.3f} outside the letter")
print(f"glyph coverage mean={matte.mean():.4f} max={matte.max():.3f} leak={leak:.1f}")

# --- squircle mask and hairline, 4x supersampled and box-filtered --------------
hi = CANVAS * SUPERSAMPLE
half = (SQUIRCLE * SUPERSAMPLE) / 2.0
centre = hi / 2.0
axis = np.arange(hi, dtype=np.float32) + 0.5 - centre


def superellipse(radius: float) -> np.ndarray:
    """Hard |u|^n + |v|^n <= 1 coverage of a superellipse on the supersampled grid."""
    unit = np.abs(axis) / radius
    field = np.empty((hi, hi), dtype=np.float32)
    for start in range(0, hi, 512):
        field[start : start + 512] = (
            unit[start : start + 512, None] ** EXPONENT + unit[None, :] ** EXPONENT
        )
    return (field <= 1.0).astype(np.float32)


def downsample(grid: np.ndarray) -> np.ndarray:
    return grid.reshape(CANVAS, SUPERSAMPLE, CANVAS, SUPERSAMPLE).mean(axis=(1, 3))


mask = downsample(superellipse(half))
ring = downsample(superellipse(half) - superellipse(half - 1.5 * SUPERSAMPLE)) * 0.09

# --- composite ----------------------------------------------------------------
glyph_alpha = np.asarray(
    Image.fromarray((matte * 255).astype(np.uint8), "L").resize(
        (SQUIRCLE, SQUIRCLE), Image.LANCZOS
    )
).astype(np.float32) / 255.0
alpha_field = np.zeros((CANVAS, CANVAS), dtype=np.float32)
alpha_field[INSET : INSET + SQUIRCLE, INSET : INSET + SQUIRCLE] = glyph_alpha
alpha_field = np.clip(alpha_field, 0.0, 1.0) * mask

paper_rgb = np.repeat(paper_rgb_y[:, None, :], CANVAS, axis=1)
out = paper_rgb * (1.0 - alpha_field[:, :, None]) + ink_rgb[None, None, :] * alpha_field[:, :, None]
out = out * (1.0 - ring[:, :, None]) + np.array([20.0, 20.0, 20.0]) * ring[:, :, None]

master = Image.fromarray(
    np.dstack([np.clip(out, 0, 255), np.clip(mask * 255.0, 0, 255)]).astype(np.uint8), "RGBA"
)

# --- verify the artefacts the icon must not have ------------------------------
alpha = np.asarray(master)[:, :, 3]
corners = [int(alpha[y, x]) for y, x in ((0, 0), (0, -1), (-1, 0), (-1, -1))]
if any(corners):
    raise SystemExit(f"corners are not transparent: {corners}")
if int(alpha[CANVAS // 2, CANVAS // 2]) != 255:
    raise SystemExit("mark centre is not opaque")

edge_profile = np.asarray(master)[CANVAS // 2, INSET - 2 : INSET + 16, 0].astype(int)
if np.abs(np.diff(edge_profile[6:])).max() > 6:
    raise SystemExit(f"paper is not smooth behind the hairline: {edge_profile.tolist()}")
print(f"edge profile r-channel (x={INSET - 2}..{INSET + 15})={edge_profile.tolist()}")

MASTER.parent.mkdir(parents=True, exist_ok=True)
master.save(MASTER)
for path, size in ((WEB, 256), (FAVICON, 256)):
    path.parent.mkdir(parents=True, exist_ok=True)
    master.resize((size, size), Image.LANCZOS).save(path, optimize=True)

print(f"alpha corners={corners} centre=255")
for path in (MASTER, WEB, FAVICON):
    print(f"wrote {path.relative_to(ROOT)} ({path.stat().st_size} bytes)")
