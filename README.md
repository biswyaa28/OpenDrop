<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/branding/logo-full-white.svg">
  <img src="assets/branding/logo-full.svg" alt="OpenDrop logo" width="420">
</picture>

</div>

# OpenDrop

[![Checks](https://github.com/biswyaa28/OpenDrop/actions/workflows/checks.yml/badge.svg)](https://github.com/biswyaa28/OpenDrop/actions/workflows/checks.yml)
[![Latest release](https://img.shields.io/github/v/release/biswyaa28/OpenDrop)](https://github.com/biswyaa28/OpenDrop/releases/latest)
[![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)

Zero-infrastructure file, folder and clipboard transfer between macOS and
Android. No accounts, no servers, no VPN — devices find each other and send
bytes directly over the local network or the internet.

Website: [opendrop-app.pages.dev](https://opendrop-app.pages.dev/)\
Releases: [github.com/biswyaa28/OpenDrop/releases](https://github.com/biswyaa28/OpenDrop/releases)

## Quick install (macOS)

Install or update the latest Apple silicon build in one line:

```bash
curl -fsSL https://raw.githubusercontent.com/biswyaa28/OpenDrop/master/install.sh | bash
```

The script downloads the newest release, verifies its SHA-256 against
`SHA256SUMS.txt` before mounting anything, installs `OpenDrop.app` to
`/Applications`, clears the quarantine attribute and launches it. Installing
from the terminal is what avoids the macOS browser quarantine warning — no
notarization certificate required.

## Download

Everything lives on the [latest release](https://github.com/biswyaa28/OpenDrop/releases/latest).
Releases newer than v0.3.0 also mirror their binaries on Cloudflare Pages
(`opendrop-downloads.pages.dev`) for fast browser and in-app downloads; GitHub
Releases remains the archive and source of checksums.

| Platform | File | Requirements |
| --- | --- | --- |
| macOS | `OpenDrop-<version>-macos-arm64.dmg` | Apple silicon (M-series), macOS 12+ |
| Android | `OpenDrop-<version>-android-arm64.apk` | arm64, Android 7.0+ (API 24) |
| Both | `SHA256SUMS.txt` | SHA-256 checksums for every artifact |

**macOS (manual fallback):** prefer the [quick install](#quick-install-macos)
command above. To install by hand, open the DMG and drag **OpenDrop** to
Applications. The app is not notarized, so if macOS blocks the first launch run
`xattr -cr /Applications/OpenDrop.app`, or use
**System Settings → Privacy & Security → Open Anyway**.

**Android:** open the APK and allow installs from your browser or file manager.
On Android 13+ you may need **App info → ⋮ → Allow restricted settings** first.
Notification access is optional — it only enables notification sync to paired
devices, and the foreground transfer service runs without it.

### Verify your download

Every release ships `SHA256SUMS.txt`. Verify after downloading:

```bash
shasum -a 256 -c SHA256SUMS.txt    # macOS
sha256sum -c SHA256SUMS.txt        # Linux
```

The updater manifest (`latest.json`) carries the same digests, so an in-app
update is checked against the same values.

## Updates

OpenDrop updates itself. On launch, periodically while it stays open, and when
the window returns to the foreground, it reads `latest.json` from the Cloudflare
Pages mirror (`opendrop-downloads.pages.dev`) with the GitHub release asset as a
fallback, compares versions, downloads the signed artifact and verifies it
before installing. The manifest keeps GitHub URLs as a fallback for older
Android builds.

- **macOS** — the updater archive (`OpenDrop.app.tar.gz`) is signed with
  minisign; the public key is compiled into the app.
- **Android** — the APK is handed to the system package installer, which
  enforces that the signing certificate matches the installed app.

## How it works

- Each device has a permanent Ed25519 identity; its endpoint ID is both its
  address and its pairing key.
- Pairing is mutual: one device shows a short code, the other approves. QR codes
  and `opendrop://pair?...` links work too.
- Discovery is automatic — mDNS and a UDP beacon on the LAN, relays across the
  internet when the peers are not on the same network. LAN discovery and the
  IP/Tailscale probe use port `53318`, leaving LocalSend's `53317` free so both
  apps can advertise on the same Mac at once.
- Transfers are streamed directly between peers over QUIC (TLS 1.3), verified
  with BLAKE3. Clipboard sync rides the same encrypted channel.
- **Resumable transfers.** The receiver keeps a verified `.opendrop.part` file
  next to the final name plus an atomic `.meta` sidecar. If the link drops, the
  sender retries with exponential backoff (1+2+4+8 s) and resumes from the last
  acknowledged byte instead of starting over.
- **Android background transfers.** An active transfer is promoted to a
  `dataSync` foreground service holding partial wake and high-performance Wi-Fi
  locks, so a locked screen or a backgrounded app keeps receiving.

## Security model

- Transport is QUIC with TLS 1.3; payloads never leave the two paired devices.
- Filenames from a peer are sanitized: `..`, absolute paths and separator
  tricks are stripped, and resume state is validated against a fixed
  `[0-9a-f]{64}` key shape so a peer cannot steer a write outside the download
  directory.
- The Android WebView bridge confines every file path it is handed to
  `cacheDir`/`filesDir`, and the Tauri opener scope is limited to the download
  and document directories.
- LAN discovery metadata is visible to other devices on the same network.
  Treat discovery as local-network information, not a secret.

## Development

Requires Node 22+, Rust stable, and — for Android builds — an Android SDK with
NDK 27 and JDK 17.

```bash
npm install
npm run tauri dev
```

Run the full check suite (this is what CI runs):

```bash
npm run check     # typecheck, vitest, cargo fmt --check, clippy -D warnings, cargo test
npm run build     # production frontend bundle
```

Package:

```bash
npx tauri build --bundles dmg,app                            # macOS
npx tauri android build --apk --target aarch64               # Android
```

### Releasing

`scripts/release.sh` is the supported release path. It bumps every version
field, builds and signs both platforms, refuses to run if the Android keystore
no longer matches the previous release, mirrors the binaries on Cloudflare
Pages, and publishes the assets with a generated `latest.json`.

```bash
# the script refuses a dirty tree or a branch behind origin, bumps every
# version field, then commits and pushes the bump itself
./scripts/release.sh 0.3.0
```

The release mirror lives in the `opendrop-downloads` Cloudflare Pages project.
Local releases need `CLOUDFLARE_API_TOKEN` (Account → Cloudflare Pages → Edit)
and `CLOUDFLARE_ACCOUNT_ID` in the environment or `~/.tauri/opendrop.env`;
GitHub Actions reads the same names from repository secrets. The website is a
static directory deployed to `opendrop-app` by `.github/workflows/pages.yml` on
pushes to `master` that touch `website/`.

GitHub Actions runs the same checks on every push, and `.github/workflows/release.yml`
can build a release from a `v*` tag. Neither is required — the local script
produces an identical (and independently signed) result.

No `.env` file is needed to build or run OpenDrop. See
[`.env.example`](.env.example) for the optional release-time overrides.

## Project layout

| Path | Contents |
| --- | --- |
| `src/` | React + TypeScript UI (Vite) |
| `src-tauri/src/` | Rust core — QUIC transport, pairing, discovery, resume |
| `src-tauri/gen/android/` | Generated Android project (Kotlin bridge) |
| `website/` | Static landing page, deployed to Cloudflare Pages |
| `install.sh` | One-line macOS installer |
| `scripts/release.sh` | Build, sign and publish a release |
| `scripts/deploy-pages.sh` | Deploy a directory to a Cloudflare Pages project |

## Known limitations

- macOS and Android only — no iOS, no Windows, no Linux desktop.
- arm64 only on both platforms.
- Same-network transfers do not traverse NAT; cross-network transfers rely on
  the iroh relay.
- If a device still does not appear, open the **Connection check** screen for a
  live report of the network address, discovery listeners, direct-connect port
  and nearby peers, including the next step to try.

## Contributing

Development setup, the check suite and pull-request rules live in
[CONTRIBUTING.md](CONTRIBUTING.md). Security issues go through
[SECURITY.md](SECURITY.md) — never a public issue. The licences of the bundled
libraries are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), and
user-visible changes are recorded in [CHANGELOG.md](CHANGELOG.md).

## License

OpenDrop is licensed under the **GNU Affero General Public License v3.0**
(AGPL-3.0-only). See [LICENSE](LICENSE) for the full text.
