# Changelog

All notable changes are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[semantic versioning](https://semver.org/).

## [Unreleased]

## [0.4.2] — 2027-01-02

### Fixed

- Android transfers now read seekable picker documents through their retained
  file descriptors, including during iroh import and transfer reads, avoiding
  scoped-storage permission failures without copying large files into cache.

## [0.4.1] — 2027-01-02

### Fixed

- Android sends seekable picker documents from their retained file descriptors,
  avoiding a second file-sized cache copy for large local files.
- Failed Android document opens now stop before the transfer backend receives
  an unreadable `content://` URI.

## [0.4.0] — 2026-12-29

### Added

- Launch update popup with release notes, download and install progress, and
  remind-me-later actions while transfers are idle.
- Vite browser preview for the shared screens without the native engine.

### Changed

- Connection Check now lives in Settings and is linked from Devices and the
  empty Send view; legacy `check` links route to Settings.
- Default device names are generic (`MacBook Air`, `MacBook Pro`, `Mac`,
  `Android phone`) instead of broadcasting the local hostname, and existing
  hostname defaults migrate on launch.
- Refreshed spacing, typography, transfer and device visuals, tab transitions,
  loading and progress feedback, and shortened endpoint IDs across macOS and
  Android.

## [0.3.6] — 2026-12-29

### Fixed

- In-app update checks no longer miss releases published while OpenDrop stays
  open in the tray: the app now re-checks in the background and when the window
  returns to the foreground, and reads `latest.json` from the fast Cloudflare
  Pages mirror with the GitHub release asset as a fallback.
- Release publishing waits longer for the Cloudflare Pages mirror to serve new
  assets before failing the workflow.

## [0.3.5] — 2026-12-29

### Fixed

- Paired devices reachable over the iroh relay stay online in the Send view
  instead of being marked offline when LAN discovery cannot see them. The Mac
  app also stays out of App Nap while the engine runs, keeping presence probes
  responsive when the window is hidden to the menu bar.

## [0.3.4] — 2026-12-29

### Added

- **Connection check** screen (new tab, also linked from Devices and the empty
  Send view) reports the local network address, mDNS/UDP discovery listeners,
  direct-connect probe port, nearby peers and receiving state, with an
  actionable fix for anything that failed and a copyable report.
- Re-sending an unchanged file reuses a cached BLAKE3 hash after checking its
  size and modification time, so restarts no longer rehash large files before
  they can be sent.

### Changed

- Received blobs are exported without re-reading and re-hashing the whole file
  a second time; `.part` files are still verified before they are resumed.
- Terminal transfer events now arrive after the history record is persisted,
  letting desktop and Android update immediately without polling.
- Folder ZIP staging stores already-compressed images, videos, audio, archives
  and documents without deflate and compresses everything else at level 1.
- Quick Share transfers use 256 KiB chunks, buffered disk writes, a single
  vectored write per frame and 120 ms progress throttling.
- Android stages selected content URIs and shared files with up to 4 parallel
  copy workers and 256 KiB copy buffers while preserving selection order.
- Resume metadata checkpoints are written as compact JSON without an fsync per
  checkpoint.

### Fixed

- OpenDrop now uses port `53318` for the LAN UDP beacon and the TCP
  direct-connect probe instead of `53317`, so it no longer collides with
  LocalSend and both apps can advertise on one host at the same time.
- Conflict checks and part-offset scans no longer block the async runtime, and
  the first retry delay is 500 ms instead of 1 s.

## [0.3.3] — 2026-12-18

### Added

- Settings → About & updates now has **Auto updates** (download and install
  available updates automatically for the next launch) and **Remind me about
  updates** (show or hide the update popup) switches, both on by default.
  Existing settings files inherit the enabled defaults.
- The update banner now offers **Install** and **Remind me later**, with a
  24-hour snooze scoped to the offered version.

### Changed

- macOS header is now a 52px full-width drag bar; empty space drags the
  window, buttons remain clickable, and double-click toggles maximize.
- Native traffic lights sit at 20px from the left edge and are vertically
  centered with the logo and header pills on the overlay title bar.
- Sidebar, header pills, cards, and settings detail cards share a consistent
  24px gutter at every desktop window width.
- The duplicated **Send** heading inside the staging card was removed.
- Unreachable paired devices in Send to are now shown as **Offline** with
  their action disabled.

## [0.3.2] — 2026-12-17

### Added

- macOS menu-bar menu now opens on a plain left click and stays in sync with
  app state: status line (Quick Share and receiving state, nearby count),
  Open OpenDrop, New Drop / Send Files…, Nearby devices, Recent drops,
  Pause/Resume Receiving, Settings…, Launch at Login, About OpenDrop and Quit.
- **Pause Receiving** setting (`receiving_paused`): incoming file offers are
  declined immediately while paused, with the same outcome as a manual decline
  and no approval sheet. Available from both the tray menu and Settings.
- **Launch at Login** for macOS via `SMAppService`, shown only when the service
  exists at runtime.
- `scripts/generate-tray-icon.py` rebuilds the menu-bar template asset from
  `public/logo-icon-simple.png`.

### Fixed

- macOS menu-bar icon now uses the full-weight OpenDrop mark instead of a thin,
  hollow outline fragment. The template asset is regenerated as a 36×36 canvas
  (18 pt at 2x) with transparent corners and solid black silhouettes.

## [0.3.1] — 2026-12-16

### Changed

- Website moved from Vercel to Cloudflare Pages at
  `https://opendrop-app.pages.dev/`.
- Release binaries and `latest.json` are mirrored to Cloudflare Pages
  (`https://opendrop-downloads.pages.dev/`) before GitHub Releases are
  published; GitHub keeps the archival assets and checksums.
- The macOS updater manifest now points directly at the Cloudflare Pages
  mirror. Android manifests keep the GitHub `url` for shipped v0.3.0 clients
  and add a Pages `cdn_url` preferred by newer builds. The Rust downloader
  accepts both URL prefixes.

## [0.3.0] — 2026-12-16

### Changed

- UI redesign: monochrome tokens, bundled Geist and Geist Mono (offline), outline-free
  layered surfaces, category-card Settings, a thin scaleX transfer progress bar
  with Retry, a fixed app shell with a scrolling content area, and a frosted
  Android top bar with a floating icon pill. Clipboard settings now live only
  in Settings.
- The transfer mode switch stays compact at 260px instead of spanning the form,
  and the repository ships the Figma Make bootstrap and static deployment
  configuration.
- Surfaces no longer carry drawn outlines. Every edge is now a 1px ring at
  8–14% of the ink plus a two-layer shadow (contact + ambient), so cards read
  as floating panels instead of wireframe boxes. The old hairlines were a
  single mid-grey `#858585` on 53 rules; they inherit `--edge-ring-color` now.
- The default Paper theme used to set `--shadow-card: none` and let geometry
  and hairlines carry elevation, which is what made the app look cluttered.
  It now casts a shallow shadow like the other themes.
- Elevation degrades per platform: touch targets drop the cast shadow and keep
  the ring (Material marks height with tone, and a per-card blur is a per-frame
  cost in the Android WebView), while desktop keeps the full shadow. macOS's
  "Increase contrast" turns the ring up to 32%.
- Clipboard sync is one switch again. "Live Clipboard Sync" was a second
  toggle for the same feature, so it is merged into **Clipboard Sync**:
  enabling it both accepts clips sent by a peer and captures local copies
  automatically while the app is in the foreground. The scope selector
  (paired only / all discovered) still sits underneath it.
  `settings.clipboard_sync` is the source of truth; the localStorage live-
  capture store is now a mirror that `App.tsx` reconciles.
- The Preferences tab is grouped into collapsible sections — General,
  Clipboard, Sharing, Notifications, Sound & Haptics and Interface — instead
  of one eleven-row list. Each collapsed header still shows its own state.
- The relay fallback toggle is gone. Relays are always allowed, so a transfer
  between two networks never sits at "connecting" with no way out.
- `mdns-sd` 0.13 → 0.22 for both the iroh address lookup and Quick Share
  discovery, using the `ResolvedService` / `ScopedIp` API. This picks up the
  RFC 6762 fixes, including an out-of-bounds panic in HINFO parsing found by
  fuzzing (a malformed LAN packet could crash the discovery thread).
- First-party crypto is unified on the digest 0.11 generation (`sha2` 0.11,
  `hmac` 0.13, `hkdf` 0.13), removing the duplicate 0.10 stack that OpenDrop
  itself was pulling in. The remaining `sha2` 0.10 comes from Tauri's `wry`.

### Fixed

- macOS asked for Bluetooth permission again on every launch. The Quick Share
  beacon allocated a `CBPeripheralManager` before reading the standing TCC
  decision, and allocating one is what raises the prompt, so a denial was
  never respected. The advertiser now reads `+[CBManager authorization]`
  first and stays off when access is denied or restricted — mDNS still
  carries Quick Share, so nothing is lost. Note that a *grant* is keyed to the
  app's code signature: these builds are ad-hoc signed, so every rebuilt
  binary is a new identity to TCC and asks once more. Run one copy of the app
  and the grant sticks.
- macOS menu bar showed a solid square instead of the OpenDrop mark. The tray
  reused the app icon — a full-colour square plate — as a *template* image,
  and macOS template images are drawn from their alpha channel alone, so the
  plate flattened into a block. The menu bar now ships its own
  `icons/tray-template.png`: the drop on a transparent background, 44px
  (22pt at 2x), stroked at 2pt so it carries the same weight as the system's
  own status items. Two tests guard the asset (decodes, square, transparent
  corners), because a decode failure there aborts tray setup.
- macOS: closing the window or quitting while it is in native fullscreen left
  a black "OpenDrop" fullscreen Space on screen with nothing rendering into
  it. Both paths now leave fullscreen first and let the animation finish
  before the window is hidden or the process exits.

## [0.2.1] — 2026-12-11

### Fixed

- CI releases: the Android job now configures the runner's preinstalled SDK
  instead of `android-actions/setup-android@v3`, whose `sdkmanager tools` call
  fails on cmdline-tools 16.
- CI releases: a relative Android `storeFile` resolves against the project, not
  the Gradle daemon's working directory, so the decoded keystore is found.
- CI releases: the NDK is pinned to 27.0.12077973, matching the documented
  toolchain instead of whichever NDK the runner image ships.
- The release workflow builds the tag under test rather than the default branch.

### Changed

- The npm package is scoped as `@biswyaa/opendrop`; the unscoped name is taken.
  `package.json` now carries `repository`, `homepage`, `bugs`, `author` and
  `description`, and the Rust package is marked `publish = false`.
- Internal signing paths and messages use the OpenDrop name. The Android
  certificate DN remains `CN=MonoDrop`: it is the immutable identity of the
  existing signing key, and renaming it would strand installed apps.
- The macOS bundle declares `minimumSystemVersion 12.0`, matching the docs.
- The release script requires a clean, up-to-date `master` and commits the
  version bump itself.
- A `v*` tag now triggers the Release workflow, which skips when the release
  already ships assets; `scripts/release.sh` and CI cannot race.

## [0.2.0] — 2026-12-11

### Added

- **Activity view** — a single place for transfer history, queue state and
  per-item progress.
- **Dock navigation** and a shared theme system, so the monochrome UI has one
  source of truth for colour and spacing.
- Theme switching on the landing page, including a no-gradient fallback.

### Changed

- The app and the website were rebuilt together so the marketing screenshots and
  the shipped UI describe the same product.
- Quick Share's CoreBluetooth dependency is scoped to macOS. Linux builds now
  compile, and the BLE-only helpers are gated behind
  `cfg(any(target_os = "macos", test))`.
- `npm run check` now runs the Vitest suite; CI executes the same command.
- macOS bundle declares `minimumSystemVersion 12.0`, matching the README.

### Fixed

- `objc2` was compiled on Linux, where it asserts `compile_error!`; the crate is
  now declared per-target.
- Release ordering: the version bump is committed and pushed before the tag, so
  the tag always describes the published artifacts.

## [0.1.3] — 2026-12-08

### Security

- Resume state from a peer is validated against a fixed `[0-9a-f]{64}` shape and
  the key is always recomputed locally, closing a path-traversal route.
- Pairing attempts are rate-limited per peer (3 per 10 minutes) and charged
  before any channel or sheet is allocated.
- LAN discovery is bounded: 256 peers, 5 s per-source cooldown, 30 s TTL.
- Dependency refresh covering the published advisories.

### Fixed

- Reconnect and resume stability after a dropped link.
- Android file paths from the WebView bridge are confined to `cacheDir` and
  `filesDir`.

## [0.1.2] — 2026-12-04

### Added

- Resumable transfers with verified `.opendrop.part` and atomic `.meta` state.
- Android foreground `dataSync` service with partial wake and Wi-Fi locks.
- One-line macOS installer (`curl -fsSL …/install.sh | bash`) that verifies the
  release checksum before mounting.
- Custom cursor, enabled by default.

### Fixed

- Release signing on Android accepts the current `apksigner` certificate output.
- Landing page download links point at the published release.

## [0.1.1] — 2026-12-04

### Added

- Initial public release: pairing, LAN discovery, QUIC transfer, clipboard sync
  and the macOS + Android builds.

[Unreleased]: https://github.com/biswyaa28/OpenDrop/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/biswyaa28/OpenDrop/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/biswyaa28/OpenDrop/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/biswyaa28/OpenDrop/compare/v0.1.3...v0.2.0
[0.1.3]: https://github.com/biswyaa28/OpenDrop/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/biswyaa28/OpenDrop/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/biswyaa28/OpenDrop/releases/tag/v0.1.1
