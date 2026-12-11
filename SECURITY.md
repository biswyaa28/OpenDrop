# Security Policy

OpenDrop moves files between devices over an encrypted peer-to-peer connection,
so a defect in pairing, path handling or the updater can have real consequences.
Reports are welcome and will be taken seriously.

## Supported versions

Security fixes land on the latest release. Only the newest `0.2.x` build is
supported; older tags are kept for reproducibility, not for backports.

| Version | Supported |
| --- | --- |
| 0.2.x | ✅ |
| < 0.2 | ❌ |

## Reporting a vulnerability

**Do not open a public issue.** Use GitHub's private reporting:

1. Go to <https://github.com/biswyaa28/OpenDrop/security/advisories/new>
2. Describe the issue and how to reproduce it.

If GitHub is unavailable to you, contact the maintainer
[@biswyaa28](https://github.com/biswyaa28) directly and say you have a security
report — do not include exploit details in a public message.

### What to include

- Affected version or commit.
- Platform (macOS or Android) and, for Android, the OS version.
- Whether the two devices were paired, on the same LAN, or connected through
  the relay.
- Reproduction steps, and any `latest.json` / log excerpts that are relevant.
- Impact as you understand it.

### What to expect

- Acknowledgement within 7 days.
- An assessment and a remediation plan within 30 days for confirmed issues.
- Credit in the release notes unless you ask to stay anonymous.
- Please give 90 days before public disclosure, or less if a fix ships sooner.

## Scope

In scope:

- Pairing and identity handling (`src-tauri/src/p2p.rs`, `storage.rs`).
- Path handling for received files, folders and resume state
  (`file_names.rs`, `resume.rs`, `staging.rs`).
- The Android WebView bridge and its path confinement
  (`MainActivity.kt`, `android_update.rs`).
- LAN discovery and its metadata exposure (`quickshare/`).
- Release integrity: `install.sh`, `latest.json`, signing and update checks.
- The update path on both platforms.

Out of scope:

- An attacker who already controls the unlocked device or its OS account.
- Denial of service from a device on the same LAN (discovery is deliberately
  visible to the local network; see the README).
- Reports that require a rooted device or a modified build.
- Vulnerabilities in third-party crates with no reachable path in OpenDrop —
  still useful, but report them upstream as well.

## Known limitations, documented rather than fixed

These are accepted and tracked publicly so nobody spends time rediscovering
them:

- The four-digit pairing code is a confirmation step, not a cryptographic
  commitment; it is derived from public endpoint identifiers.
- LAN discovery broadcasts a device name and OS type in cleartext to the local
  network. Treat discovery as local-network information, not a secret.
- Port `53317` is shared with LocalSend; both cannot advertise on one host.

## Safe harbour

Good-faith research that follows this policy will not be reported to GitHub or
pursued legally. Do not access other people's data, do not run automated scans
against other users' devices, and do not test against devices you do not own.
