#!/usr/bin/env bash
# OpenDrop one-line installer for macOS (Apple silicon).
#
#   curl -fsSL https://raw.githubusercontent.com/biswyaa28/OpenDrop/master/install.sh | bash
#
# Fetches the latest release, verifies its SHA-256, installs OpenDrop.app to
# /Applications, and clears the quarantine attribute.
set -euo pipefail

REPO="biswyaa28/OpenDrop"
API_URL="https://api.github.com/repos/${REPO}/releases/latest"
APP_NAME="OpenDrop.app"
APP_DEST="/Applications/${APP_NAME}"

step() { printf '==> %s\n' "$*"; }
fail() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

if [[ "$(uname -s)" != "Darwin" ]]; then
  fail "OpenDrop's installer only supports macOS (detected $(uname -s))."
fi

if [[ "$(uname -m)" != "arm64" ]]; then
  fail "OpenDrop requires Apple silicon (arm64); detected $(uname -m)."
fi

for command in curl shasum hdiutil ditto; do
  command -v "$command" >/dev/null 2>&1 ||
    fail "'$command' is required but was not found on PATH."
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/opendrop-install.XXXXXX")"
MOUNT_DIR="${TMP_DIR}/mnt"
MOUNTED=0

cleanup() {
  if [[ "$MOUNTED" -eq 1 ]]; then
    hdiutil detach "$MOUNT_DIR" -quiet -force >/dev/null 2>&1 || true
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

step "Fetching the latest release metadata"
RELEASE_JSON="$(curl -fsSL --retry 3 --retry-delay 2 "$API_URL")" ||
  fail "could not fetch release metadata from $API_URL"

DMG_URL="$(printf '%s' "$RELEASE_JSON" |
  grep -oE 'https://[^"]+/OpenDrop-[^"/]+-macos-arm64\.dmg' |
  head -n 1 || true)"
[[ -n "$DMG_URL" ]] ||
  fail "no macOS arm64 .dmg asset was found in the latest release."

SUMS_URL="$(printf '%s' "$RELEASE_JSON" |
  grep -oE 'https://[^"]+/SHA256SUMS\.txt' |
  head -n 1 || true)"

DMG_NAME="${DMG_URL##*/}"
DMG_PATH="${TMP_DIR}/${DMG_NAME}"

step "Downloading ${DMG_NAME}"
curl -fL --retry 3 --retry-delay 2 --progress-bar \
  -o "$DMG_PATH" "$DMG_URL" ||
  fail "failed to download $DMG_URL"

if [[ -n "$SUMS_URL" ]]; then
  step "Verifying SHA-256 checksum"
  SUMS_PATH="${TMP_DIR}/SHA256SUMS.txt"
  curl -fsSL --retry 3 --retry-delay 2 -o "$SUMS_PATH" "$SUMS_URL" ||
    fail "failed to download $SUMS_URL"

  EXPECTED_SHA="$(awk -v name="$DMG_NAME" \
    '$2 == name { print tolower($1); exit }' "$SUMS_PATH")"
  [[ -n "$EXPECTED_SHA" ]] ||
    fail "SHA256SUMS.txt has no entry for $DMG_NAME."

  ACTUAL_SHA="$(shasum -a 256 "$DMG_PATH" | awk '{ print tolower($1) }')"
  [[ "$ACTUAL_SHA" == "$EXPECTED_SHA" ]] ||
    fail "checksum mismatch for $DMG_NAME (expected $EXPECTED_SHA, got $ACTUAL_SHA)."
else
  printf 'warning: SHA256SUMS.txt is missing from the latest release; skipping checksum verification.\n' >&2
fi

step "Mounting disk image"
mkdir -p "$MOUNT_DIR"
hdiutil attach "$DMG_PATH" -nobrowse -quiet -mountpoint "$MOUNT_DIR" ||
  fail "could not mount $DMG_NAME"
MOUNTED=1
[[ -d "${MOUNT_DIR}/${APP_NAME}" ]] ||
  fail "${APP_NAME} was not found inside the disk image."

step "Stopping any running OpenDrop instance"
pkill -x opendrop 2>/dev/null || true
sleep 1

step "Installing to ${APP_DEST}"
[[ -w /Applications ]] ||
  fail "/Applications is not writable by $(id -un); use an admin account."
rm -rf "$APP_DEST"
ditto "${MOUNT_DIR}/${APP_NAME}" "$APP_DEST" ||
  fail "failed to copy $APP_NAME to /Applications"
xattr -cr "$APP_DEST"

step "Unmounting disk image"
hdiutil detach "$MOUNT_DIR" -quiet -force ||
  fail "could not unmount $MOUNT_DIR"
MOUNTED=0

step "Launching OpenDrop"
open "$APP_DEST"

printf '\nOpenDrop is installed at %s\n' "$APP_DEST"
