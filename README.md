# OpenDrop

Zero-infrastructure, cross-network file, folder and clipboard transfer for macOS
and Android. No accounts, no custom servers, no VPN: peers find each other with
iroh's public discovery/relay infrastructure and transfer bytes directly
whenever the network allows it.

## Download

Every push to `master` builds both apps and publishes them to the
[latest release](https://github.com/biswyaa28/opendrop/releases/latest):

| Platform | File | Requirements |
| --- | --- | --- |
| macOS | `MonoDrop-<version>-macos-arm64.dmg` | Apple silicon (M-series), macOS 11+ |
| Android | `MonoDrop-<version>-android-arm64.apk` | Android 8.0 (API 24)+, arm64 |

The macOS build is ad-hoc signed but not notarized, so the first launch needs
right-click → **Open**, or:

```sh
xattr -cr /Applications/MonoDrop.app
```

The Android APK is signed with the release key; allow installing from your
browser or file manager when prompted, then open the file, and grant
Notification Access (see Releases below) so OpenDrop can alert you to incoming
transfers.

## Stack

| Layer | Choice |
| --- | --- |
| Shell | Tauri v2 — macOS desktop app, Android app (`src-tauri/gen/android`) |
| Transport | `iroh` 1.4.1 with `presets::N0` — QUIC, Ed25519 identity, DNS/Pkarr discovery, hole punching, free n0 relays |
| Payloads | `iroh-blobs` 0.104.1 with `fs-store` — disk-backed BLAKE3 verified streaming |
| LAN discovery | `mdns-sd` 0.13.11 on `_opendrop._udp.local.` plus a UDP beacon on port `53317` |
| Persistence | Plain files in Tauri's app data directory |
| Frontend | React 19 + Tailwind v4, strict CSP, no remote origins |

## How it works

- **Identity** is a permanent Ed25519 key in `secret.key` (mode `0600`). The
  derived `EndpointId` is the device's stable address and the pairing key.
- **Pairing is explicit and mutual.** The initiator opens a control stream and sends `pair_request`; the other device shows a 4-digit SAS derived from both endpoint IDs and must approve it. Only that approval persists the peer. The code is computed from the two public endpoint IDs, so it shows *which* device is asking — it is not a secret and does not prove the absence of an impostor. The actual guarantee is the explicit approval plus the pinned Ed25519 identity every connection is authenticated against. QR
  codes carry the endpoint ID plus on-link `ip:port` hints so a Personal Hotspot
  can pair without any discovery round trip; the same string can be pasted as a
  `opendrop://pair?...` link. A nickname typed during pairing becomes the
  peer's display name.
- **Discovery is triple.** mDNS advertises `_opendrop._udp.local.` (id/name/os
  TXT records, re-registered when the device is renamed), a UDP beacon on
  `53317` covers networks that filter multicast (Android hotspots), and iroh's
  own DNS/Pkarr + relay addressing covers the wider internet. Resolved LAN and
  ticket addresses are injected into an in-memory `MemoryLookup`, so dialing
  never waits for global DNS propagation.
- **Control channel** is length-prefixed JSON on `/opendrop/control/1`:
  pairing, offers, decisions, progress acknowledgement and text snippets. It
  never carries file bytes. A transfer id is chosen by the sender, so the
  receiver rejects an offer that reuses the id of a pending or running
  transfer — otherwise a second offer would silently steal the first one's
  decision channel and the sheet on screen could resolve the wrong transfer.
- **Data channel** is the standard `iroh-blobs` ALPN. A sender imports the
  selection as a BLAKE3 collection, holds temporary pins for the lifetime of
  the transfer, and sends a `BlobTicket` inside the offer. The receiver streams
  the collection, rejects any path that could escape the download directory,
  and verifies the downloaded collection against the approved manifest (file
  count, names, per-file sizes) **before** writing anything to disk.
- **Incoming offers** are queued for the sheet, but only the first four are:
  further offers are declined immediately instead of waiting out the
  five-minute decision timeout behind a sheet nobody will ever see.
- **Text snippets** ride the encrypted control stream, are limited to 64 KB and
  are only accepted from paired devices — they are rendered and persisted
  immediately, so an unpaired endpoint that merely knows the device address
  cannot push one.
- **Cancellation is immediate.** A cancel sends `transfer_failed { "Cancelled
  by peer" }` to the other device and then closes the connection, so the peer
  never sits in its 180 s idle timeout: a receiver reports the failure to its
  sender over the control stream, and a sender that drops the connection makes
  the receiver's download fail at once. Either way the local side is recorded
  as `cancelled`, and re-recording never duplicates a history entry.
- **Android integration** lives in `MainActivity.kt`: a `MulticastLock` for
  mDNS, camera permission plus a `WebChromeClient` bridge for QR scanning, the
  system Share Sheet, background staging of `content://` selections, a
  keep-screen-on flag, a hardware-Back handler that first closes the pairing
  sheet and otherwise returns to Send, and a public `Download/OpenDrop` export
  (MediaStore on API 29+, legacy scanner below) so received files appear in the
  Files app and Gallery. The export runs on a worker thread and answers through
  a callback: copying a folder synchronously used to block the WebView's
  JavaScript thread for the whole copy. WebView remote debugging is only
  enabled in debuggable builds. `android.permission.VIBRATE` is declared so
  `navigator.vibrate()` is not silently dropped by the WebView.
- **Opening a received file on Android** cannot use its private app path — no
  other app may read it. The history Open action goes through the Android
  bridge: it uses the exported MediaStore entry when the copy exists and a
  `FileProvider` URI otherwise, both launched with
  `FLAG_GRANT_READ_URI_PERMISSION`.
- **Events** pushed to the frontend: `incoming-offer`, `transfer-progress`,
  `peers-updated`, `settings-updated`, `incoming-text-snippet`,
  `incoming-pair-request`, `outgoing-pair-pending`, `peer-paired`.

## IPC commands

| Command | Purpose |
| --- | --- |
| `get_identity` | Endpoint ID, device name, OS, shareable endpoint ticket |
| `get_settings` / `update_settings` | Read and validate persisted settings |
| `get_peers` | Trusted peers merged with live mDNS/beacon neighbours |
| `pair_with_peer` | Dial an Endpoint ID (with optional addresses and nickname) and exchange pairing metadata |
| `get_local_addrs` | On-link `ip:port` hints embedded in pairing QR codes |
| `respond_to_pair_request` | Approve or decline an inbound pairing request |
| `remove_paired_peer` | Forget trust for an Endpoint ID |
| `send_paths` | Import paths and start an offer; returns a transfer ID |
| `send_text_snippet` | Send a short text/clipboard payload to a paired peer |
| `cancel_transfer` | Abort an in-flight send or receive and notify the peer |
| `respond_to_offer` / `decline_offer` | Answer a pending `incoming-offer` |
| `get_transfer_history` / `clear_transfer_history` | Read or erase the latest 50 transfer records |
| `cleanup_staged_paths` | Delete Android staging copies for removed/cleared items |

Commands with arguments use `rename_all = "snake_case"`, so from JavaScript
call `invoke("send_paths", { paths, peer_id })`.

## Transfer phases

`preparing` (hashing/importing the selection) → `offering` (waiting for the
peer to answer) → `transferring` → `completed` | `declined` | `failed` |
`cancelled`. The UI shows every phase in the bottom transfer banner, with a
Cancel button while a transfer is still running.

## Persisted files

Created under Tauri's `app_data_dir` (macOS:
`~/Library/Application Support/com.opendrop.app/`):

- `secret.key` — 32 raw Ed25519 secret bytes, `0600` on Unix
- `settings.json` — user settings, rewritten atomically
- `paired_peers.json` — peer records; `is_paired` is preserved per record so a
  device that was merely seen never becomes trusted after a restart
- `transfer_history.json` — the latest 50 terminal transfers, including text
  snippet previews (masked for sensitive snippets)

Downloaded blobs live in `app_cache_dir/blobs`. A 30-minute `FsStore` GC sweep
reclaims them once the transfer's temporary tags are released after export. The
interval is long on purpose: a sweep only sees references, and a partially
written blob has none, so a sweep landing mid-transfer can unlink the data
underneath the downloader. Each receive additionally holds a `Store::batch`
open for its whole life, which pins the in-progress payload.

## Settings

Device name, six monochrome themes, shape/surface/typography style, auto-accept
from paired devices, public relay fallback, header telemetry, synthesized sounds,
haptics, and the download folder (desktop only — Android writes to
`Download/OpenDrop` through MediaStore).

## Development

```sh
npm install
npm run tauri dev
```

Verification:

```sh
npm run build         # tsc + vite production bundle
cd src-tauri
cargo check           # no warnings
cargo test --lib      # path safety, manifest verification, trust, history, SAS
cargo build
```

Packaging:

```sh
npx tauri build --bundles app

# Android needs the SDK, NDK and a JDK 17 on the environment.
export ANDROID_HOME="$HOME/Library/Android/sdk"
export NDK_HOME="$ANDROID_HOME/ndk/27.0.12077973"
export JAVA_HOME="$(/usr/libexec/java_home -v 17)"
npx tauri android build --apk --target aarch64
```

### Releases

`.github/workflows/release.yml` builds and signs the macOS `.dmg` and the
signed Android `aarch64` `.apk` on GitHub Actions runners and attaches them to
a GitHub Release:

- push a tag matching `v*` (e.g. `v0.2.0`) → builds and publishes a release
- **Actions → Release → Run workflow** → builds without publishing a new commit
  (`tag_name` defaults to the version in `src-tauri/tauri.conf.json`)

Runs are concurrency-grouped by `release-${{ github.ref }}` with
`cancel-in-progress: true`, so superseded runs never waste runner minutes, and
the job needs `contents: write` to publish to GitHub Releases.

Asset names carry the `version` from `src-tauri/tauri.conf.json`
(`MonoDrop-<version>-macos-arm64.dmg`, `MonoDrop-<version>-android-arm64.apk`),
so bump that field when you cut a version. Only the arm64 slices are built:
Apple silicon for macOS and `aarch64` for Android. A `SHA256SUMS.txt` covering
both assets is generated and attached to every release.

Android release signing requires three repository secrets (set once):

```sh
gh secret set ANDROID_KEYSTORE_BASE64 < <(base64 -i ~/opendrop-release.keystore)
gh secret set ANDROID_KEYSTORE_PASSWORD   # store/key password
gh secret set ANDROID_KEY_ALIAS           # key alias, e.g. opendrop
```

The keystore is decoded into `src-tauri/gen/android/release.keystore` and
`src-tauri/gen/android/keystore.properties` at build time, and both are removed
in an `if: always()` cleanup step. `src-tauri/gen/android/keystore.properties`,
`*.keystore` and `*.jks` are git-ignored. Without the secrets the APK is not
signed with the release key and may not upgrade over earlier installs.

The macOS build is ad-hoc signed only; notarization needs an Apple Developer
identity and is not wired up. On first launch, right-click **MonoDrop.app** and
choose **Open**, or run:

```sh
xattr -cr /Applications/MonoDrop.app
```

On Android, grant Notification Access so OpenDrop can alert you to incoming
transfers: **Settings → Apps → Special app access → Notification access →
OpenDrop** (toggle on). On some devices this appears under **Restricted
Settings** when you first open the app.

### Transport tuning

The QUIC transport defaults — keep-alive, idle timeout and congestion
controller — live in `src-tauri/src/transport.rs` so they can be measured rather
than guessed. `src-tauri/examples/throughput.rs` A/Bs the congestion controller
over a real blob download on the LAN path:

```sh
cd src-tauri

# both ends in one process, compared back to back
cargo run --profile bench --example throughput -- --ab --size-mb 256 --runs 5

# or split across two devices on the same network (the shape that settles it)
cargo run --profile bench --example throughput -- --serve --size-mb 512
cargo run --profile bench --example throughput -- --pull '<TICKET=...>' --runs 5
```

Measured in November 2026 on one host — medians of 256 MiB runs: stock 131.6 and
134.4 MiB/s against BBRv3 125.4 and 125.8 in-process, and 139.6 against 140.9
MiB/s over 128 MiB in the two-process shape. BBRv3 shows no advantage and is
slightly slower when both ends share a CPU, so the app ships the stock
controller; `CONGESTION_CONTROLLER` in `p2p.rs` is the one line to flip. Treat
the ~140 MiB/s plateau as a flow-control ceiling rather than a controller one,
and re-run `--serve`/`--pull` on two devices before revisiting.

## Known limits

- iOS is not initialised; only macOS and Android targets exist.
- Android has no foreground service, so a transfer still stops if the system
  reclaims the backgrounded process. The screen is kept awake, not the process.
- A received file exists twice on Android: the app-private copy that history
  opens, and the `Download/OpenDrop` copy other apps can read.
- An incoming transfer is refused when the destination lacks the free space for
  the offer's declared total (plus 32 MB of headroom).
- Changing the relay fallback setting takes effect on the next launch, since the
  endpoint is bound once at startup.
- There is no resume/retry: an interrupted transfer must be started again.
- Sending a folder imports `TryReference` blobs, which fall back to a copy in the
  app cache when the store cannot reference the original file; a large send can
  therefore need comparable free space in the cache.
- Android staging copies are deleted when a transfer ends, is cancelled, or the
  item is removed from the staging list — but not if the app is killed mid-share.
