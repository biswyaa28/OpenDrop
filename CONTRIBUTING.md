# Contributing to OpenDrop

Thanks for taking a look. OpenDrop is a Tauri 2 app: a React + TypeScript UI,
a Rust core that owns the QUIC transport and file handling, and a generated
Android project with a Kotlin bridge for the pieces Tauri does not cover.

## Before you start

- **Security issues** go through [SECURITY.md](SECURITY.md), never a public
  issue.
- **Questions and ideas** belong in
  [Discussions](https://github.com/biswyaa28/OpenDrop/discussions).
- **Bugs and feature requests** use the issue templates.
- For anything larger than a fix, open an issue first so the approach can be
  agreed before you spend time on it.

## Development setup

Requirements:

- Node 22+
- Rust stable (`rust-toolchain.toml` pins the channel)
- macOS 12+ for the desktop build
- For Android only: Android SDK, NDK 27, JDK 17

```bash
npm install
npm run tauri dev          # desktop app with hot reload
```

No `.env` file is needed to build or run. See [`.env.example`](.env.example) for
the optional release-time overrides.

## Checks

Run the same gate CI runs before opening a pull request:

```bash
npm run check    # typecheck, vitest, cargo fmt --check, clippy -D warnings, cargo test
npm run build    # production frontend bundle
```

`npm run check` is the contract. A pull request that fails it will not be
merged, and CI runs it on every push and every pull request.

## Pull requests

1. Fork the repository and branch from `master`.
2. Keep the change focused. One behaviour per pull request; split refactors from
   features.
3. Add or update tests for anything that parses input, touches a path, or
   changes transfer state.
4. Update the README or `CHANGELOG.md` when user-visible behaviour changes.
5. Open the pull request against `master`. The template asks for the checks you
   ran and any platform you could not test.

Commit messages: imperative mood, a short subject line, and a body only when the
reason is not obvious (`fix(resume): ...`, `feat(ui): ...`, `docs: ...`).
Commits must use a real identity — **no `Co-Authored-By` or AI-attribution
trailers**.

### Areas that need care

- `src/components/PairModal.tsx` is the pairing surface. It has a history of
  regressions; describe the exact user flow you tested in the pull request.
- `src-tauri/src/resume.rs`, `file_names.rs` and `staging.rs` decide where bytes
  are written. A peer-supplied value must never become a path.
- `install.sh` runs via `curl | bash`. Any change must keep checksum
  verification before the disk image is mounted.
- `.github/workflows/release.yml` and `scripts/release.sh` must agree; a version
  or signing mismatch strands existing installs.

## Releasing

Maintainers only.

```bash
./scripts/release.sh 0.3.0
```

The script requires a clean, up-to-date `master`, bumps all six version fields,
commits and pushes the bump, builds and signs both platforms, compares the APK
certificate against the previous release, mirrors the artifacts on Cloudflare
Pages (`opendrop-downloads`), and publishes the assets with a generated
`latest.json`. Local releases need `CLOUDFLARE_API_TOKEN` and
`CLOUDFLARE_ACCOUNT_ID` in the environment or `~/.tauri/opendrop.env`. A `v*`
tag also triggers the Release workflow; the workflow skips when the release
already ships assets, so the two paths do not race. The website deploys to the
`opendrop-app` Pages project through `.github/workflows/pages.yml`; both
workflows read the same two repository secrets.

## Licence

OpenDrop is AGPL-3.0-only. By contributing you agree that your contribution is
licensed under the same terms (inbound = outbound). There is no CLA.
