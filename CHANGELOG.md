# Changelog

All notable changes are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[semantic versioning](https://semver.org/).

## [Unreleased]

### Changed

- `mdns-sd` 0.13 → 0.22 for both the iroh address lookup and Quick Share
  discovery, using the `ResolvedService` / `ScopedIp` API. This picks up the
  RFC 6762 fixes, including an out-of-bounds panic in HINFO parsing found by
  fuzzing (a malformed LAN packet could crash the discovery thread).
- First-party crypto is unified on the digest 0.11 generation (`sha2` 0.11,
  `hmac` 0.13, `hkdf` 0.13), removing the duplicate 0.10 stack that OpenDrop
  itself was pulling in. The remaining `sha2` 0.10 comes from Tauri's `wry`.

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

[Unreleased]: https://github.com/biswyaa28/OpenDrop/compare/v0.2.1...HEAD
[0.2.1]: https://github.com/biswyaa28/OpenDrop/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/biswyaa28/OpenDrop/compare/v0.1.3...v0.2.0
[0.1.3]: https://github.com/biswyaa28/OpenDrop/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/biswyaa28/OpenDrop/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/biswyaa28/OpenDrop/releases/tag/v0.1.1
