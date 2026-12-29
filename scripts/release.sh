#!/usr/bin/env bash
export PATH="$HOME/.cargo/bin:$PATH"
# Build, sign and publish an OpenDrop release with a static latest.json.
#
#   ./scripts/release.sh 0.3.0
#
# Requires: node, npx (Tauri CLI), gh (authenticated), curl, the updater private
# key at ~/.tauri/opendrop.key, src-tauri/gen/android/keystore.properties, and
# Cloudflare Pages credentials (CLOUDFLARE_API_TOKEN, CLOUDFLARE_ACCOUNT_ID).
set -euo pipefail

VERSION="${1:-}"
VERSION="${VERSION#v}"

if [[ -z "$VERSION" ]]; then
  echo "usage: $0 <version>   (for example: ./scripts/release.sh 0.3.0)" >&2
  exit 1
fi

if ! [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "error: '$VERSION' is not a semantic version like 0.3.0" >&2
  exit 1
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# A release must be cut from an up-to-date master: `gh release create` tags the
# tip of the default branch, so building from a stale or dirty tree publishes a
# tag that does not describe the artifacts.
BRANCH="$(git rev-parse --abbrev-ref HEAD)"
if [[ "$BRANCH" != "master" ]]; then
  echo "error: releases are cut from master (currently on '$BRANCH')" >&2
  exit 1
fi
if [[ -n "$(git status --porcelain)" ]]; then
  echo "error: the working tree is dirty; commit or stash first" >&2
  git status --short >&2
  exit 1
fi
git fetch --quiet origin "$BRANCH"
if [[ "$(git rev-list --count "HEAD..origin/$BRANCH")" -ne 0 ]]; then
  echo "error: $BRANCH is behind origin/$BRANCH; pull before releasing" >&2
  exit 1
fi

REPO="biswyaa28/OpenDrop"
TAG="v${VERSION}"
OUT_DIR="/tmp/opendrop-release"
KEY_PATH="${TAURI_SIGNING_PRIVATE_KEY_PATH:-$HOME/.tauri/opendrop.key}"
NOTES="${RELEASE_NOTES:-OpenDrop ${VERSION}}"

# Release binaries and the website live in separate Pages projects so a
# release deploy never overwrites the landing page.
PAGES_DOWNLOADS_PROJECT="opendrop-downloads"
PAGES_BRANCH="master"
CDN_BASE="https://opendrop-downloads.pages.dev"

for command in node npx gh curl; do
  if ! command -v "$command" >/dev/null 2>&1; then
    echo "error: '$command' is required but was not found on PATH" >&2
    exit 1
  fi
done

if [[ ! -f "$KEY_PATH" ]]; then
  echo "error: updater signing key not found at $KEY_PATH" >&2
  echo "       generate one with: npx tauri signer generate -w ~/.tauri/opendrop.key" >&2
  exit 1
fi

if [[ ! -f src-tauri/gen/android/keystore.properties ]]; then
  echo "error: Android release signing is not configured." >&2
  echo "       expected src-tauri/gen/android/keystore.properties" >&2
  exit 1
fi

# The persistent OpenDrop key is the only key that can upgrade an existing
# install. Fail before a multi-minute build if it (or its password) is missing,
# and never let Gradle fall back to a debug or freshly generated key.
KEYSTORE_FILE="$(sed -n 's/^storeFile=//p' src-tauri/gen/android/keystore.properties | head -n 1)"
KEYSTORE_FILE="${KEYSTORE_FILE:-$HOME/opendrop-release.keystore}"
KEYSTORE_FILE="${KEYSTORE_FILE/#\~/$HOME}"
if [[ ! -f "$KEYSTORE_FILE" ]]; then
  echo "error: release keystore not found at $KEYSTORE_FILE" >&2
  echo "       restore ~/opendrop-release.keystore before releasing" >&2
  exit 1
fi

# Optional shell file holding TAURI_SIGNING_PRIVATE_KEY_PASSWORD and, for
# local releases, the Cloudflare Pages credentials.
if [[ -f "$HOME/.tauri/opendrop.env" ]]; then
  # shellcheck disable=SC1090
  source "$HOME/.tauri/opendrop.env"
fi

# Fail before the version bump commit and multi-minute build if the mirror
# cannot be published. The release manifest points at Cloudflare Pages URLs.
if [[ -z "${CLOUDFLARE_API_TOKEN:-}" || -z "${CLOUDFLARE_ACCOUNT_ID:-}" ]]; then
  echo "error: Cloudflare Pages credentials are required to publish release downloads." >&2
  echo "       set CLOUDFLARE_API_TOKEN and CLOUDFLARE_ACCOUNT_ID in the environment" >&2
  echo "       (or ~/.tauri/opendrop.env); the token needs Account > Cloudflare Pages > Edit." >&2
  exit 1
fi

export TAURI_SIGNING_PRIVATE_KEY="$(cat "$KEY_PATH")"

echo "==> Bumping version to ${VERSION}"
node -e '
const fs = require("node:fs");
const version = process.argv[1];

function update(file, mutate) {
  if (!fs.existsSync(file)) return;
  const data = JSON.parse(fs.readFileSync(file, "utf8"));
  mutate(data);
  fs.writeFileSync(file, JSON.stringify(data, null, 2) + "\n");
}

function replace(file, pattern, replacement) {
  if (!fs.existsSync(file)) return;
  const text = fs.readFileSync(file, "utf8");
  if (!pattern.test(text)) {
    throw new Error(`version was not found in ${file}`);
  }
  const next = text.replace(pattern, replacement);
  if (next !== text) {
    fs.writeFileSync(file, next);
  }
}

update("package.json", (pkg) => {
  pkg.version = version;
});
update("src-tauri/tauri.conf.json", (conf) => {
  conf.version = version;
});
update("package-lock.json", (lock) => {
  lock.version = version;
  if (lock.packages && lock.packages[""]) {
    lock.packages[""].version = version;
  }
});

// The Rust crate and its lockfile carry the same version as the JS side; a
// mismatch makes the updater compare the wrong release.
replace("src-tauri/Cargo.toml", /^version = "[^"]+"/m, `version = "${version}"`);
replace(
  "src-tauri/Cargo.lock",
  /(name = "opendrop"\nversion = ")[^"]+(")/,
  `$1${version}$2`,
);

// Tauri writes these properties from tauri.conf.json during an Android build,
// but the release bump runs before that build and the generated file is what
// Gradle actually reads. versionCode is read by the Play Store, so it must
// increase monotonically: 0.3.0 -> 3000.
const [major, minor, patch] = version.split(".").map(Number);
const versionCode = major * 1_000_000 + minor * 1_000 + patch;
const properties = "src-tauri/gen/android/app/tauri.properties";
if (fs.existsSync(properties)) {
  let text = fs.readFileSync(properties, "utf8");
  text = text.replace(
    /^tauri\.android\.versionName=.*$/m,
    `tauri.android.versionName=${version}`,
  );
  text = text.replace(
    /^tauri\.android\.versionCode=.*$/m,
    `tauri.android.versionCode=${versionCode}`,
  );
  fs.writeFileSync(properties, text);
}
' "$VERSION"

# Publish the bump before tagging. The version files are the only thing this
# script touches, so the commit is scoped to them and never sweeps in unrelated
# work. Re-running a release that was already bumped is a no-op.
echo "==> Recording the version bump"
if [[ -n "$(git status --porcelain -- package.json package-lock.json src-tauri/tauri.conf.json src-tauri/Cargo.toml src-tauri/Cargo.lock)" ]]; then
  git add package.json package-lock.json src-tauri/tauri.conf.json src-tauri/Cargo.toml src-tauri/Cargo.lock
  git commit -m "chore(release): v${VERSION}"
  git push origin "$BRANCH"
  echo "    pushed the bump to origin/${BRANCH}"
else
  echo "    version files already say ${VERSION}; nothing to commit"
fi

echo "==> Building macOS app + DMG (updater artifacts enabled)"
npx tauri build --bundles dmg,app

DMG="$(find src-tauri/target/release/bundle/dmg -maxdepth 1 -type f -name '*.dmg' -print -quit)"
APP_TAR="$(find src-tauri/target/release/bundle/macos -maxdepth 1 -type f -name '*.app.tar.gz' -print -quit)"
APP_SIG="${APP_TAR}.sig"

if [[ -z "$DMG" || ! -f "$DMG" ]]; then
  echo "error: no DMG was produced under src-tauri/target/release/bundle/dmg" >&2
  exit 1
fi
if [[ -z "$APP_TAR" || ! -f "$APP_TAR" ]]; then
  echo "error: no updater archive was produced (expected OpenDrop.app.tar.gz)" >&2
  exit 1
fi
if [[ ! -s "$APP_SIG" ]]; then
  echo "error: missing updater signature at $APP_SIG" >&2
  exit 1
fi

echo "==> Building Android APK (arm64)"
npx tauri android build --apk --target aarch64

APK="$(find src-tauri/gen/android/app/build/outputs/apk -type f \
  -name '*release*.apk' ! -name '*unsigned*' \
  \( -path '*arm64*' -o -path '*aarch64*' \) -print -quit)"
if [[ -z "$APK" ]]; then
  APK="$(find src-tauri/gen/android/app/build/outputs/apk -type f \
    -name '*release*.apk' ! -name '*unsigned*' -print -quit)"
fi
if [[ -z "$APK" || ! -f "$APK" ]]; then
  echo "error: no signed release APK was produced under src-tauri/gen/android" >&2
  exit 1
fi

# Android only accepts an update signed by the certificate that installed the
# previous version. Compare the new APK against the last published release
# before anything is uploaded: publishing a differently signed APK would strand
# every existing install behind "App not installed".
find_apksigner() {
  if command -v apksigner >/dev/null 2>&1; then
    command -v apksigner
    return 0
  fi
  local root candidate
  for root in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" \
    "$HOME/Library/Android/sdk" \
    "/opt/homebrew/share/android-commandlinetools" \
    "/usr/local/share/android-commandlinetools"; do
    [[ -n "$root" && -d "$root/build-tools" ]] || continue
    candidate="$(find "$root/build-tools" -maxdepth 2 -type f -name apksigner 2>/dev/null | sort -V | tail -n 1)"
    if [[ -n "$candidate" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  return 1
}

APKSIGNER="$(find_apksigner || true)"
if [[ -z "$APKSIGNER" ]]; then
  echo "error: apksigner was not found; install the Android build-tools" >&2
  exit 1
fi

cert_sha256() {
  "$APKSIGNER" verify --print-certs "$1" 2>/dev/null \
    | sed -n -E 's/^.*certificate SHA-256 digest: //p' \
    | head -n 1 \
    | tr -d '\r'
}

cert_dn() {
  "$APKSIGNER" verify --print-certs "$1" 2>/dev/null \
    | sed -n -E 's/^.*certificate DN: //p' \
    | head -n 1 \
    | tr -d '\r'
}

BASELINE_TAG="${SIGNING_BASELINE_TAG:-v0.1.3}"
BASELINE_DIR="$(mktemp -d)"
if ! gh release download "$BASELINE_TAG" --repo "$REPO" \
  --pattern '*android-arm64.apk' --dir "$BASELINE_DIR" >/dev/null 2>&1; then
  rm -rf "$BASELINE_DIR"
  echo "error: could not download the ${BASELINE_TAG} APK to compare signing certificates" >&2
  exit 1
fi
BASELINE_APK="$(find "$BASELINE_DIR" -type f -name '*.apk' -print -quit)"
NEW_CERT="$(cert_sha256 "$APK")"
BASELINE_CERT="$(cert_sha256 "$BASELINE_APK")"
rm -rf "$BASELINE_DIR"

if [[ -z "$NEW_CERT" || -z "$BASELINE_CERT" ]]; then
  echo "error: could not read the APK signing certificate" >&2
  echo "       new=${NEW_CERT:-<none>} baseline=${BASELINE_CERT:-<none>}" >&2
  exit 1
fi
if [[ "$NEW_CERT" != "$BASELINE_CERT" ]]; then
  echo "error: APK signing certificate changed" >&2
  echo "       ${BASELINE_TAG}: ${BASELINE_CERT}" >&2
  echo "       new APK : ${NEW_CERT}" >&2
  echo "       restore the OpenDrop signing key; this APK cannot upgrade existing installs" >&2
  exit 1
fi

# Android only accepts an update signed by the certificate that installed the
# previous version. The signing key was generated in 2026 under the working name
# "MonoDrop"; that DN is a fixed internal artefact and cannot be renamed without
# stranding every installed app. It is not the product name and never appears in
# the UI, so this is the one place the legacy string is expected.
LEGACY_CERT_DN="CN=MonoDrop"

NEW_DN="$(cert_dn "$APK")"
if [[ "$NEW_DN" != *"$LEGACY_CERT_DN"* ]]; then
  echo "error: APK certificate DN is '${NEW_DN}', expected ${LEGACY_CERT_DN}" >&2
  exit 1
fi
echo "    certificate ${NEW_CERT} (${NEW_DN}) matches ${BASELINE_TAG}"

echo "==> Collecting release assets in ${OUT_DIR}"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"

DMG_NAME="OpenDrop-v${VERSION}-macos-arm64.dmg"
APK_NAME="OpenDrop-v${VERSION}-android-arm64.apk"

cp "$DMG" "$OUT_DIR/$DMG_NAME"
cp "$APP_TAR" "$OUT_DIR/OpenDrop.app.tar.gz"
cp "$APP_SIG" "$OUT_DIR/OpenDrop.app.tar.gz.sig"
cp "$APK" "$OUT_DIR/$APK_NAME"

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

DMG_SHA="$(sha256_of "$OUT_DIR/$DMG_NAME")"
APP_SHA="$(sha256_of "$OUT_DIR/OpenDrop.app.tar.gz")"
APK_SHA="$(sha256_of "$OUT_DIR/$APK_NAME")"

# Exact artifact sizes: the desktop updater needs them when the CDN omits
# Content-Length, and Android uses them for progress from the first chunk.
# `wc -c` is portable across macOS and Linux; the source files are the exact
# bytes that were just copied into OUT_DIR.
APP_SIZE="$(wc -c < "$APP_TAR" | tr -d ' ')"
APK_SIZE="$(wc -c < "$APK" | tr -d ' ')"

# A manifest with size: 0 silently disables progress reporting in both
# updaters, so refuse to publish rather than ship a manifest nobody can use.
require_size() {
  local name="$1" value="$2" file="$3"
  if [[ ! "$value" =~ ^[0-9]+$ ]] || (( 10#$value <= 0 )); then
    echo "error: could not read the size of $file (${name}='${value}')" >&2
    exit 1
  fi
}
require_size APP_SIZE "$APP_SIZE" "$APP_TAR"
require_size APK_SIZE "$APK_SIZE" "$APK"

{
  printf '%s  %s\n' "$DMG_SHA" "$DMG_NAME"
  printf '%s  %s\n' "$APP_SHA" "OpenDrop.app.tar.gz"
  printf '%s  %s\n' "$APK_SHA" "$APK_NAME"
} > "$OUT_DIR/SHA256SUMS.txt"

echo "==> Writing latest.json"
SIGNATURE="$(cat "$APP_SIG")"
export VERSION SIGNATURE OUT_DIR NOTES APK_SHA APP_SIZE APK_SIZE

node -e '
const fs = require("node:fs");
const path = require("node:path");

const version = process.env.VERSION;
const githubBase = `https://github.com/biswyaa28/OpenDrop/releases/download/v${version}`;
const cdnBase = `https://opendrop-downloads.pages.dev/v${version}`;

const manifest = {
  version,
  notes: process.env.NOTES,
  pub_date: new Date().toISOString(),
  platforms: {
    "darwin-aarch64": {
      signature: process.env.SIGNATURE,
      // The Tauri updater follows whatever URL the manifest names, so existing
      // 0.3.0 desktops switch to the Cloudflare Pages mirror immediately.
      url: `${cdnBase}/OpenDrop.app.tar.gz`,
      size: Number(process.env.APP_SIZE),
    },
    "android-aarch64": {
      version,
      // Android APKs are verified by the Android package manager against the
      // release keystore; the updater signature field stays empty here.
      signature: "",
      // Shipped 0.3.0 Android builds reject any URL outside the GitHub release
      // prefix, so keep `url` there and let new builds prefer `cdn_url`.
      url: `${githubBase}/OpenDrop-v${version}-android-arm64.apk`,
      cdn_url: `${cdnBase}/OpenDrop-v${version}-android-arm64.apk`,
      sha256: process.env.APK_SHA,
      size: Number(process.env.APK_SIZE),
    },
  },
};

fs.writeFileSync(
  path.join(process.env.OUT_DIR, "latest.json"),
  JSON.stringify(manifest, null, 2) + "\n",
);
'

# The Pages project hosts only the newest release (Direct Upload replaces the
# deployment on each release). Older versions stay archived on GitHub Releases.
SITE_DIR="$OUT_DIR/site"
SITE_VERSION_DIR="$SITE_DIR/v${VERSION}"
mkdir -p "$SITE_VERSION_DIR"
cp "$OUT_DIR/$DMG_NAME" "$SITE_VERSION_DIR/$DMG_NAME"
cp "$OUT_DIR/OpenDrop.app.tar.gz" "$SITE_VERSION_DIR/OpenDrop.app.tar.gz"
cp "$OUT_DIR/OpenDrop.app.tar.gz.sig" "$SITE_VERSION_DIR/OpenDrop.app.tar.gz.sig"
cp "$OUT_DIR/$APK_NAME" "$SITE_VERSION_DIR/$APK_NAME"
cp "$OUT_DIR/SHA256SUMS.txt" "$SITE_VERSION_DIR/SHA256SUMS.txt"
cp "$OUT_DIR/latest.json" "$SITE_DIR/latest.json"

echo "==> Mirroring release assets to Cloudflare Pages (${PAGES_DOWNLOADS_PROJECT})"
"$ROOT/scripts/deploy-pages.sh" "$PAGES_DOWNLOADS_PROJECT" "$SITE_DIR" "$PAGES_BRANCH"

# The manifest now points at these URLs; do not publish it until Pages serves
# the exact assets.
for url in \
  "${CDN_BASE}/v${VERSION}/OpenDrop.app.tar.gz" \
  "${CDN_BASE}/v${VERSION}/${APK_NAME}"; do
  served=false
  for _ in $(seq 1 20); do
    if curl -fsSI --max-time 15 "$url" >/dev/null 2>&1; then
      served=true
      break
    fi
    sleep 3
  done
  if [[ "$served" != "true" ]]; then
    echo "error: Cloudflare Pages did not serve ${url}" >&2
    exit 1
  fi
done

echo "==> Publishing GitHub release ${TAG}"
ASSETS=(
  "$OUT_DIR/$DMG_NAME"
  "$OUT_DIR/OpenDrop.app.tar.gz"
  "$OUT_DIR/$APK_NAME"
  "$OUT_DIR/latest.json"
  "$OUT_DIR/SHA256SUMS.txt"
)

if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
  gh release upload "$TAG" "${ASSETS[@]}" --repo "$REPO" --clobber
  gh release edit "$TAG" --repo "$REPO" --latest
else
  gh release create "$TAG" "${ASSETS[@]}" \
    --repo "$REPO" \
    --title "OpenDrop ${TAG}" \
    --notes "$NOTES" \
    --latest
fi

echo
echo "Released ${TAG}"
echo "  ${OUT_DIR}/latest.json"
echo "  https://github.com/${REPO}/releases/latest/download/latest.json"
echo "  ${CDN_BASE}/v${VERSION}/"
