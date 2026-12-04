<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/branding/logo-full-white.svg">
  <img src="assets/branding/logo-full.svg" alt="OpenDrop logo" width="420">
</picture>

</div>

# OpenDrop

Zero-infrastructure file, folder and clipboard transfer between macOS and
Android. No accounts, no servers, no VPN — devices find each other and send
bytes directly over the local network or the internet.

Website: [opendrop-biswyaa.vercel.app](https://opendrop-biswyaa.vercel.app/)

## Quick Install (macOS)

Install or update the latest Apple silicon build in one line:

```bash
curl -fsSL https://raw.githubusercontent.com/biswyaa28/OpenDrop/master/install.sh | bash
```

The script downloads the latest release, verifies its SHA-256, installs
`OpenDrop.app` to `/Applications`, and clears the quarantine attribute for you.
Installing from the terminal avoids the macOS browser quarantine warning.

## Download

Get the apps from the [latest release](https://github.com/biswyaa28/OpenDrop/releases/latest).

| Platform | File | Requirements |
| --- | --- | --- |
| macOS | `OpenDrop-<version>-macos-arm64.dmg` | Apple silicon (M-series) |
| Android | `OpenDrop-<version>-android-arm64.apk` | Android 8.0+, arm64 |
| Both | `SHA256SUMS.txt` | SHA-256 checksums |

**macOS (manual fallback):** prefer the
[Quick Install](#quick-install-macos) command above, which avoids the browser
quarantine warning. To install by hand, open the DMG and drag **OpenDrop** to
Applications. The app isn't notarized, so if macOS blocks the first launch,
either run `xattr -cr /Applications/OpenDrop.app` or use
**System Settings → Privacy & Security → Open Anyway**.

**Android:** open the APK and allow installs from your browser/file manager.
On Android 13+ you may need **App info → ⋮ → Allow restricted settings** first.
Notification access is optional (only for syncing notifications to paired
devices).

## How it works

- Each device has a permanent Ed25519 identity; its endpoint ID is its address
  and pairing key.
- Pairing is mutual: one device shows a 4-digit code, the other approves. QR
  codes and `opendrop://pair?...` links work too.
- Discovery is automatic (mDNS + UDP beacon on the LAN, relays across the
  internet).
- Transfers are BLAKE3-verified and streamed directly between peers; text
  snippets and clipboard payloads ride the same encrypted channel.
- Interrupted transfers resume from the last acknowledged byte: the receiver
  keeps a verified `.opendrop.part` next to the final file and the sender
  retries with exponential backoff, so a dropped Wi-Fi link does not start over.
- Android promotes an active transfer to a foreground service with CPU and
  Wi-Fi wake locks, so a locked screen or a backgrounded app keeps receiving.

## Development

```sh
npm install
npm run tauri dev
```

Build and verify:

```sh
npm run build         # tsc + vite production bundle
cd src-tauri && cargo check && cargo test --lib
```

Package (Android needs SDK, NDK 27 and JDK 17):

```sh
npx tauri build --bundles app
npx tauri android build --apk --target aarch64
```

## Known limits

- macOS and Android only (no iOS).

## License

OpenDrop is licensed under the **GNU Affero General Public License v3.0**
(AGPL-3.0). See [LICENSE](LICENSE) for the full text.
