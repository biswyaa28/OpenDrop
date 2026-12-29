#!/usr/bin/env python3
"""Generate the macOS menu-bar template icon from the OpenDrop mark.

The menu bar tints a template image by its alpha channel alone, so the asset
must be a monochrome silhouette on a transparent background. The source mark is
`assets/branding/logo-icon-simple.png`; we crop it to its opaque bounds, thicken its
line-art strokes slightly so they survive the downscale with full weight, scale
it with LANCZOS into a 36x36 canvas (18 pt at 2x) with ~2 px padding, and keep
that alpha with pure black RGB.

Usage:
    python3 scripts/generate-tray-icon.py
"""

from pathlib import Path

from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "assets" / "branding" / "logo-icon-simple.png"
OUTPUT = ROOT / "src-tauri" / "icons" / "tray-template.png"

CANVAS = 36
PADDING = 2


def main() -> None:
    source = Image.open(SOURCE).convert("RGBA")
    alpha = source.getchannel("A")
    bbox = alpha.getbbox()
    if bbox is None:
        raise SystemExit(f"{SOURCE} has no opaque pixels")
    mark_alpha = alpha.crop(bbox)

    # The mark is drawn as line art; at 18 pt its 1 px strokes read as a hollow
    # outline. Dilating by ~1% of the mark height restores the full-weight
    # silhouette at icon size without closing the main negative spaces.
    stroke = max(1, round(mark_alpha.height * 0.011)) * 2 + 1
    mark_alpha = mark_alpha.filter(ImageFilter.MaxFilter(stroke))

    max_dim = CANVAS - 2 * PADDING
    scale = min(max_dim / mark_alpha.width, max_dim / mark_alpha.height)
    width = max(1, round(mark_alpha.width * scale))
    height = max(1, round(mark_alpha.height * scale))
    # Resize the alpha alone so anti-aliased edges stay smooth at icon size.
    resized = mark_alpha.resize((width, height), Image.Resampling.LANCZOS)

    icon = Image.new("RGBA", (CANVAS, CANVAS), (0, 0, 0, 0))
    offset = ((CANVAS - width) // 2, (CANVAS - height) // 2)
    icon.paste((0, 0, 0, 255), (offset[0], offset[1], offset[0] + width, offset[1] + height), resized)

    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    icon.save(OUTPUT, format="PNG")
    print(f"wrote {OUTPUT.relative_to(ROOT)} ({width}x{height} mark on {CANVAS}x{CANVAS} canvas)")


if __name__ == "__main__":
    main()
