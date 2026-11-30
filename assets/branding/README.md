# OpenDrop branding assets

Monochrome logo set derived from the original artwork in
[`source/opendrop-logo-source.jpg`](source/opendrop-logo-source.jpg).
The design is never redrawn — assets are only cropped, background-removed,
inverted for dark backgrounds, and resized.

## Files

| File | Use |
| --- | --- |
| `logo-icon.svg` / `.png` | Droplet mascot only, black on transparent |
| `logo-full.svg` / `.png` | Droplet + "OpenDrop" wordmark, black on transparent |
| `logo-icon-white.svg` / `.png` | Same icon inverted, for dark backgrounds |
| `logo-full-white.svg` / `.png` | Same lockup inverted, for dark backgrounds |
| `logo-icon-simple.svg` / `.png` | Favicon variant: motion ticks removed, strokes thickened |
| `logo-icon-simple-white.svg` / `.png` | Simplified icon, inverted |

- **SVG** is the primary format (traced vector, crisp at any size).
- **PNG** masters are transparent RGBA, 1024px on the long side.
- `logo-icon-simple` is only for 16–32px use; use `logo-icon` at 128px and above.

## Where the copies live

The app (`public/`) and the landing page (`website/`) each carry their own copy
because they are built and deployed separately. Everything else
(`favicon.ico`, `favicon-16x16.png`, `favicon-32x32.png`, `apple-touch-icon.png`,
`android-chrome-*.png`, `maskable-icon-512x512.png`, `og-image.png`,
`site.webmanifest`) is generated from the same masters; regenerate those from the
source image if the artwork ever changes.

## Rules

- Strictly black and white. No colour, gradients, or shadows.
- Keep transparent backgrounds transparent — no white boxes behind the logo.
- Give the artwork a little breathing room; never stretch it. Scale by height and
  let the width follow.
