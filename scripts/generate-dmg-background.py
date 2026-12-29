#!/usr/bin/env python3
"""Generate OpenDrop's macOS DMG Retina installer background (1x + 2x TIFF).

Uses headless Google Chrome / Chromium (from Playwright cache or system Chrome)
to render the HTML/CSS/SVG template with OpenDrop's exact brand assets:
  - assets/branding/logo-full-white.svg
  - website/ridges.webp
  - website/fonts/{SpaceGrotesk,Inter,JetBrainsMono}-latin.woff2

Outputs:
  - src-tauri/dmg/background.tiff (multi-resolution 660x400 @1x + 1320x800 @2x)

Optional flag:
  --preview  Also writes scratch previews (1x, 2x, and icon-alignment mockup)
             to /tmp/opendrop-dmg-preview/ for visual inspection.
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from urllib.parse import quote

WIDTH = 660
HEIGHT = 400
APP_POS = (180, 204)
APPS_POS = (480, 204)

ROOT = Path(__file__).resolve().parent.parent
OUT_TIFF = ROOT / "src-tauri" / "dmg" / "background.tiff"


def find_chrome() -> str:
    env = os.environ.get("CHROME_PATH")
    if env and Path(env).exists():
        return env

    candidates = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        shutil.which("google-chrome"),
        shutil.which("chromium"),
    ]
    for c in candidates:
        if c and Path(c).exists():
            return str(c)

    pw_cache = Path.home() / "Library" / "Caches" / "ms-playwright"
    if pw_cache.exists():
        for match in sorted(pw_cache.glob("chromium-*/**/Google Chrome for Testing"), reverse=True):
            if match.is_file():
                return str(match)
        for match in sorted(pw_cache.glob("chromium-*/**/chrome"), reverse=True):
            if match.is_file():
                return str(match)

    raise SystemExit("error: could not find Chrome or Chromium; set CHROME_PATH.")


def file_url(path: Path) -> str:
    return "file://" + quote(str(path.resolve()))


def build_html(*, mockup: bool = False) -> str:
    logo_url = file_url(ROOT / "assets" / "branding" / "logo-full-white.svg")
    ridges_url = file_url(ROOT / "website" / "ridges.webp")
    font_display = file_url(ROOT / "website" / "fonts" / "SpaceGrotesk-latin.woff2")
    font_body = file_url(ROOT / "website" / "fonts" / "Inter-latin.woff2")
    font_mono = file_url(ROOT / "website" / "fonts" / "JetBrainsMono-latin.woff2")
    app_icon_url = file_url(ROOT / "src-tauri" / "icons" / "128x128@2x.png")

    app_x, app_y = APP_POS
    apps_x, apps_y = APPS_POS

    mockup_html = ""
    if mockup:
        mockup_html = f"""
        <div class="mock-icon" style="left:{app_x}px; top:{app_y}px;">
          <div class="mock-glyph mock-app">
            <img src="{app_icon_url}" alt="">
          </div>
          <div class="mock-label">OpenDrop</div>
        </div>
        <div class="mock-icon" style="left:{apps_x}px; top:{apps_y}px;">
          <div class="mock-glyph mock-folder">
            <svg viewBox="0 0 120 100" fill="none">
              <path d="M8 22C8 15.37 13.37 10 20 10H43.2C46.5 10 49.65 11.35 51.9 13.75L57.1 19.25C59.35 21.65 62.5 23 65.8 23H100C106.63 23 112 28.37 112 35V82C112 88.63 106.63 94 100 94H20C13.37 94 8 88.63 8 82V22Z" fill="#5EA8EE" stroke="#85C2FF" stroke-width="1.5"/>
              <rect x="8" y="31" width="104" height="63" rx="11" fill="#4696E6"/>
              <text x="60" y="69" text-anchor="middle" fill="rgba(16,52,92,0.55)" font-family="Inter, sans-serif" font-size="30" font-weight="600">A</text>
            </svg>
          </div>
          <div class="mock-label">Applications</div>
        </div>
        """

    return f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<style>
  @font-face {{
    font-family: 'Space Grotesk';
    src: url('{font_display}') format('woff2');
    font-weight: 300 700;
    font-style: normal;
  }}
  @font-face {{
    font-family: 'Inter';
    src: url('{font_body}') format('woff2');
    font-weight: 100 900;
    font-style: normal;
  }}
  @font-face {{
    font-family: 'JetBrains Mono';
    src: url('{font_mono}') format('woff2');
    font-weight: 400 800;
    font-style: normal;
  }}

  * {{
    box-sizing: border-box;
    margin: 0;
    padding: 0;
  }}

  html, body {{
    width: {WIDTH}px;
    height: {HEIGHT}px;
    overflow: hidden;
    background: #0b0b0b;
    color: #f4f4f4;
    font-family: 'Inter', -apple-system, sans-serif;
    -webkit-font-smoothing: antialiased;
  }}

  .canvas {{
    position: relative;
    width: {WIDTH}px;
    height: {HEIGHT}px;
    overflow: hidden;
    background:
      radial-gradient(ellipse 62% 58% at 50% 42%, rgba(255, 255, 255, 0.085) 0%, rgba(255, 255, 255, 0.025) 45%, transparent 74%),
      linear-gradient(180deg, #090909 0%, #0d0d0d 55%, #070707 100%);
  }}

  /* Top hairline sheen */
  .canvas::before {{
    content: '';
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 1px;
    background: linear-gradient(90deg, transparent 8%, rgba(255,255,255,0.22) 50%, transparent 92%);
    z-index: 20;
  }}

  /* Architectural dot grid matching website --dot */
  .dots {{
    position: absolute;
    inset: 0;
    background-image: radial-gradient(rgba(255, 255, 255, 0.075) 1px, transparent 1px);
    background-size: 18px 18px;
    -webkit-mask-image: radial-gradient(ellipse 76% 68% at 50% 44%, #000 18%, rgba(0,0,0,0.45) 55%, transparent 88%);
    mask-image: radial-gradient(ellipse 76% 68% at 50% 44%, #000 18%, rgba(0,0,0,0.45) 55%, transparent 88%);
    z-index: 1;
  }}

  /* Starry alpine ridge backdrop anchored to the horizon */
  .ridges {{
    position: absolute;
    left: -18px;
    right: -18px;
    bottom: -10px;
    height: 225px;
    background: url('{ridges_url}') center bottom / 100% auto no-repeat;
    opacity: 0.48;
    filter: contrast(1.08) brightness(0.88);
    -webkit-mask-image: linear-gradient(180deg, transparent 0%, rgba(0,0,0,0.30) 28%, rgba(0,0,0,0.92) 72%, rgba(0,0,0,0.96) 100%);
    mask-image: linear-gradient(180deg, transparent 0%, rgba(0,0,0,0.30) 28%, rgba(0,0,0,0.92) 72%, rgba(0,0,0,0.96) 100%);
    z-index: 2;
  }}

  /* Soft bottom vignette to anchor footer copy and keep contrast rich */
  .ridge-shade {{
    position: absolute;
    inset: 0;
    background:
      linear-gradient(180deg, transparent 58%, rgba(7, 7, 7, 0.45) 82%, rgba(4, 4, 4, 0.88) 100%),
      radial-gradient(ellipse 80% 35% at 50% 100%, rgba(0, 0, 0, 0.55) 0%, transparent 72%);
    z-index: 3;
  }}

  /* Subtle geometric rings radiating behind the transfer stage */
  .halo-svg {{
    position: absolute;
    inset: 0;
    width: {WIDTH}px;
    height: {HEIGHT}px;
    z-index: 4;
    pointer-events: none;
  }}

  /* Minimal monochrome stars twinkling subtly above the ridges */
  .stars {{
    position: absolute;
    inset: 0;
    z-index: 3;
    pointer-events: none;
  }}

  /* Header */
  .header {{
    position: absolute;
    top: 26px;
    left: 38px;
    right: 38px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    z-index: 12;
  }}

  .brand {{
    display: flex;
    align-items: center;
    gap: 10px;
  }}

  .brand img {{
    height: 31px;
    width: auto;
    display: block;
    filter: drop-shadow(0 2px 10px rgba(0, 0, 0, 0.6));
  }}

  .pill {{
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 25px;
    padding: 0 11px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.14);
    background: rgba(255, 255, 255, 0.045);
    backdrop-filter: blur(8px);
    font-family: 'JetBrains Mono', monospace;
    font-size: 9.5px;
    font-weight: 500;
    letter-spacing: 0.11em;
    color: rgba(244, 244, 244, 0.72);
    text-transform: uppercase;
  }}

  .pill-dot {{
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: #f4f4f4;
    box-shadow: 0 0 8px rgba(255, 255, 255, 0.85);
  }}

  /* Architectural drop zone slots centered behind real Finder icons + labels */
  .slot {{
    position: absolute;
    width: 172px;
    height: 204px;
    transform: translate(-50%, -48%);
    border-radius: 26px;
    z-index: 8;
  }}

  .slot-app {{
    left: {app_x}px;
    top: {app_y}px;
    background: linear-gradient(160deg, rgba(255,255,255,0.06) 0%, rgba(16,16,16,0.72) 55%, rgba(10,10,10,0.82) 100%);
    border: 1px solid rgba(255, 255, 255, 0.14);
    box-shadow:
      0 22px 48px -20px rgba(0, 0, 0, 0.9),
      inset 0 1px 0 rgba(255, 255, 255, 0.14),
      inset 0 -1px 0 rgba(0, 0, 0, 0.45);
  }}

  .slot-apps {{
    left: {apps_x}px;
    top: {apps_y}px;
    background: linear-gradient(160deg, rgba(255,255,255,0.045) 0%, rgba(14,14,14,0.68) 55%, rgba(10,10,10,0.82) 100%);
    border: 1px dashed rgba(255, 255, 255, 0.24);
    box-shadow:
      0 22px 48px -20px rgba(0, 0, 0, 0.9),
      inset 0 0 36px rgba(255, 255, 255, 0.025);
  }}

  /* Tiny viewfinder corner ticks on the source card */
  .tick {{
    position: absolute;
    width: 10px;
    height: 10px;
    border-color: rgba(255, 255, 255, 0.42);
    border-style: solid;
    border-width: 0;
    pointer-events: none;
  }}
  .tick.tl {{ top: 10px; left: 10px; border-top-width: 1.25px; border-left-width: 1.25px; border-top-left-radius: 5px; }}
  .tick.tr {{ top: 10px; right: 10px; border-top-width: 1.25px; border-right-width: 1.25px; border-top-right-radius: 5px; }}
  .tick.bl {{ bottom: 10px; left: 10px; border-bottom-width: 1.25px; border-left-width: 1.25px; border-bottom-left-radius: 5px; }}
  .tick.br {{ bottom: 10px; right: 10px; border-bottom-width: 1.25px; border-right-width: 1.25px; border-bottom-right-radius: 5px; }}

  /* Subtle small label at top inside each slot */
  .slot-eyebrow {{
    position: absolute;
    top: 12px;
    left: 0;
    right: 0;
    text-align: center;
    font-family: 'JetBrains Mono', monospace;
    font-size: 8.5px;
    letter-spacing: 0.16em;
    color: rgba(255, 255, 255, 0.36);
    text-transform: uppercase;
  }}

  /* Center transfer pathway between the two slots */
  .pathway-wrap {{
    position: absolute;
    left: 266px;
    right: 266px;
    top: {app_y - 34}px;
    height: 80px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 11px;
    z-index: 10;
  }}

  .arrow-badge {{
    position: relative;
    width: 44px;
    height: 44px;
    border-radius: 13px;
    display: grid;
    place-items: center;
    background: linear-gradient(145deg, #2d2d2d 0%, #161616 62%, #1f1f1f 100%);
    border: 1px solid rgba(255, 255, 255, 0.22);
    box-shadow:
      0 10px 26px rgba(0, 0, 0, 0.72),
      0 0 28px rgba(255, 255, 255, 0.09),
      inset 0 1px 0 rgba(255, 255, 255, 0.28);
  }}

  .arrow-badge svg {{
    width: 19px;
    height: 19px;
    stroke: #f4f4f4;
    stroke-width: 1.85;
    stroke-linecap: round;
    stroke-linejoin: round;
    fill: none;
  }}

  .drag-caption {{
    font-family: 'JetBrains Mono', monospace;
    font-size: 8.5px;
    font-weight: 500;
    letter-spacing: 0.14em;
    color: rgba(244, 244, 244, 0.56);
    text-transform: uppercase;
    white-space: nowrap;
  }}

  /* Footer line nestled in the dark ridge mist */
  .footer {{
    position: absolute;
    left: 38px;
    right: 38px;
    bottom: 20px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    z-index: 12;
  }}

  .footer-tagline {{
    font-family: 'Space Grotesk', 'Inter', sans-serif;
    font-size: 11px;
    font-weight: 450;
    letter-spacing: -0.015em;
    color: rgba(244, 244, 244, 0.58);
  }}

  .footer-meta {{
    font-family: 'JetBrains Mono', monospace;
    font-size: 9px;
    letter-spacing: 0.1em;
    color: rgba(244, 244, 244, 0.36);
    text-transform: uppercase;
  }}

  /* Mockup icons (only used when --preview renders the alignment check) */
  .mock-icon {{
    position: absolute;
    transform: translate(-50%, -46%);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 9px;
    z-index: 30;
    pointer-events: none;
  }}
  .mock-glyph {{
    width: 112px;
    height: 112px;
    display: grid;
    place-items: center;
  }}
  .mock-app {{
    border-radius: 24px;
    background: #ffffff;
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.55);
    padding: 8px;
  }}
  .mock-app img {{
    width: 100%;
    height: 100%;
    object-fit: contain;
  }}
  .mock-folder svg {{
    width: 112px;
    height: 94px;
    filter: drop-shadow(0 12px 22px rgba(0, 0, 0, 0.5));
  }}
  .mock-label {{
    font-family: -apple-system, 'SF Pro Text', sans-serif;
    font-size: 12px;
    font-weight: 500;
    color: #f4f4f4;
    text-shadow: 0 1px 2px rgba(0, 0, 0, 0.55);
  }}
</style>
</head>
<body>
  <div class="canvas">
    <div class="dots"></div>
    <div class="ridges"></div>
    <div class="ridge-shade"></div>

    <!-- Subtle radar rings + transfer pathway line -->
    <svg class="halo-svg" viewBox="0 0 {WIDTH} {HEIGHT}" fill="none">
      <defs>
        <linearGradient id="pathFade" x1="252" y1="0" x2="408" y2="0" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#ffffff" stop-opacity="0.08"/>
          <stop offset="28%" stop-color="#ffffff" stop-opacity="0.48"/>
          <stop offset="72%" stop-color="#ffffff" stop-opacity="0.48"/>
          <stop offset="100%" stop-color="#ffffff" stop-opacity="0.08"/>
        </linearGradient>
        <radialGradient id="centerGlow" cx="50%" cy="50%" r="50%">
          <stop offset="0%" stop-color="#ffffff" stop-opacity="0.16"/>
          <stop offset="100%" stop-color="#ffffff" stop-opacity="0"/>
        </radialGradient>
      </defs>

      <!-- Whisper-quiet concentric orbital rings behind the center -->
      <circle cx="330" cy="196" r="98" stroke="rgba(255,255,255,0.045)" stroke-width="1"/>
      <circle cx="330" cy="196" r="172" stroke="rgba(255,255,255,0.032)" stroke-width="1" stroke-dasharray="2 6"/>
      <circle cx="330" cy="196" r="262" stroke="rgba(255,255,255,0.022)" stroke-width="1"/>

      <!-- Tiny crisp starfield dots in upper sky -->
      <circle cx="94" cy="96" r="1" fill="rgba(255,255,255,0.45)"/>
      <circle cx="298" cy="72" r="0.9" fill="rgba(255,255,255,0.38)"/>
      <circle cx="378" cy="88" r="1.1" fill="rgba(255,255,255,0.42)"/>
      <circle cx="586" cy="98" r="0.85" fill="rgba(255,255,255,0.35)"/>
      <circle cx="62" cy="176" r="0.8" fill="rgba(255,255,255,0.28)"/>
      <circle cx="614" cy="168" r="1" fill="rgba(255,255,255,0.34)"/>
      <circle cx="24" cy="240" r="0.7" fill="rgba(255,255,255,0.22)"/>
      <circle cx="634" cy="226" r="0.7" fill="rgba(255,255,255,0.22)"/>

      <!-- Soft glow right behind the arrow tile -->
      <circle cx="330" cy="194" r="56" fill="url(#centerGlow)"/>

      <!-- Dashed horizontal P2P transfer track connecting the two icon slots -->
      <line x1="266" y1="194" x2="394" y2="194" stroke="url(#pathFade)" stroke-width="1.4" stroke-dasharray="4 5"/>
      <circle cx="266" cy="194" r="2.5" fill="rgba(255,255,255,0.52)"/>
      <circle cx="394" cy="194" r="2.5" fill="rgba(255,255,255,0.52)"/>
    </svg>

    <header class="header">
      <div class="brand">
        <img src="{logo_url}" alt="OpenDrop">
      </div>
      <div class="pill">
        <span class="pill-dot"></span>
        <span>macOS Installer</span>
      </div>
    </header>

    <div class="slot slot-app">
      <span class="tick tl"></span>
      <span class="tick tr"></span>
      <span class="tick bl"></span>
      <span class="tick br"></span>
    </div>

    <div class="pathway-wrap">
      <div class="arrow-badge">
        <svg viewBox="0 0 24 24">
          <path d="M5 12h14"/>
          <path d="m13 6 6 6-6 6"/>
        </svg>
      </div>
      <div class="drag-caption">Drag to install</div>
    </div>

    <div class="slot slot-apps">
    </div>

    <footer class="footer">
      <div class="footer-tagline">Your files. Your devices. Zero cloud.</div>
      <div class="footer-meta">Direct · Encrypted · Open Source</div>
    </footer>

    {mockup_html}
  </div>
</body>
</html>
"""


def render(chrome: str, html_path: Path, out_png: Path, scale: int) -> None:
    cmd = [
        chrome,
        "--headless=new",
        "--disable-gpu",
        "--hide-scrollbars",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-extensions",
        f"--window-size={WIDTH},{HEIGHT}",
        f"--force-device-scale-factor={scale}",
        f"--screenshot={out_png}",
        file_url(html_path),
    ]
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--preview",
        action="store_true",
        help="Also save PNG previews and an icon-alignment mockup to /tmp/opendrop-dmg-preview",
    )
    args = parser.parse_args()

    chrome = find_chrome()
    OUT_TIFF.parent.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix="opendrop-dmg-") as tmp:
        tmp_dir = Path(tmp)
        html_path = tmp_dir / "background.html"
        html_path.write_text(build_html(mockup=False), encoding="utf-8")

        png_1x = tmp_dir / "background.png"
        png_2x = tmp_dir / "background@2x.png"

        render(chrome, html_path, png_1x, scale=1)
        render(chrome, html_path, png_2x, scale=2)

        subprocess.run(
            ["tiffutil", "-cathidpicheck", str(png_1x), str(png_2x), "-out", str(OUT_TIFF)],
            check=True,
        )

        if args.preview:
            preview_dir = Path("/tmp/opendrop-dmg-preview")
            preview_dir.mkdir(parents=True, exist_ok=True)
            shutil.copy2(png_1x, preview_dir / "background.png")
            shutil.copy2(png_2x, preview_dir / "background@2x.png")
            mock_html = tmp_dir / "mockup.html"
            mock_html.write_text(build_html(mockup=True), encoding="utf-8")
            render(chrome, mock_html, preview_dir / "mockup@2x.png", scale=2)
            print(f"Previews saved to {preview_dir}")

    size_kb = OUT_TIFF.stat().st_size / 1024
    print(f"Generated {OUT_TIFF} ({size_kb:.1f} KB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
