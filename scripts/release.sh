#!/usr/bin/env bash
export PATH="$HOME/.cargo/bin:$PATH"
# Build, sign and publish an OpenDrop release with a static latest.json.
#
#   ./scripts/release.sh 0.3.0
#
# Requires: node, npx (Tauri CLI), gh (authenticated), the updater private key
# at ~/.tauri/opendrop.key, and src-tauri/gen/android/keystore.properties.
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

REPO="biswyaa28/OpenDrop"
TAG="v${VERSION}"
OUT_DIR="/tmp/opendrop-release"
KEY_PATH="${TAURI_SIGNING_PRIVATE_KEY_PATH:-$HOME/.tauri/opendrop.key}"
NOTES="${RELEASE_NOTES:-OpenDrop ${VERSION}}"

for command in node npx gh; do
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

# Optional shell file holding TAURI_SIGNING_PRIVATE_KEY_PASSWORD.
if [[ -f "$HOME/.tauri/opendrop.env" ]]; then
  # shellcheck disable=SC1090
  source "$HOME/.tauri/opendrop.env"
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
  const next = text.replace(pattern, replacement);
  if (next === text) {
    throw new Error(`version was not found in ${file}`);
  }
  fs.writeFileSync(file, next);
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

echo "==> Collecting release assets in ${OUT_DIR}"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"

DMG_NAME="OpenDrop-v${VERSION}-macos-arm64.dmg"
APK_NAME="OpenDrop-v${VERSION}-android-arm64.apk"

cp "$DMG" "$OUT_DIR/$DMG_NAME"
cp "$APP_TAR" "$OUT_DIR/OpenDrop.app.tar.gz"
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
const base = `https://github.com/biswyaa28/OpenDrop/releases/download/v${version}`;

const manifest = {
  version,
  notes: process.env.NOTES,
  pub_date: new Date().toISOString(),
  platforms: {
    "darwin-aarch64": {
      signature: process.env.SIGNATURE,
      url: `${base}/OpenDrop.app.tar.gz`,
      size: Number(process.env.APP_SIZE),
    },
    "android-aarch64": {
      version,
      // Android APKs are verified by the Android package manager against the
      // release keystore; the updater signature field stays empty here.
      signature: "",
      url: `${base}/OpenDrop-v${version}-android-arm64.apk`,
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
