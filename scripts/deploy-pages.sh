#!/usr/bin/env bash
# Deploy a directory of static files to Cloudflare Pages (Direct Upload).
#
#   scripts/deploy-pages.sh <project-name> <directory> [branch]
#
# Requires CLOUDFLARE_API_TOKEN and CLOUDFLARE_ACCOUNT_ID in the environment.
# The token needs `Account > Cloudflare Pages > Edit`. The project is created
# on first use with <branch> as its production branch; subsequent deploys reuse
# it. Pages rejects files larger than 25 MiB, which is why release assets live
# in the separate `opendrop-downloads` project (the current APK is ~22 MB).
set -euo pipefail

PROJECT="${1:-}"
DIR="${2:-}"
BRANCH="${3:-master}"
WRANGLER_VERSION="${WRANGLER_VERSION:-4.174.0}"

if [[ -z "$PROJECT" || -z "$DIR" ]]; then
  echo "usage: $0 <project-name> <directory> [branch]" >&2
  exit 1
fi
if [[ ! -d "$DIR" ]]; then
  echo "error: deploy directory '$DIR' does not exist" >&2
  exit 1
fi
if [[ -z "${CLOUDFLARE_API_TOKEN:-}" || -z "${CLOUDFLARE_ACCOUNT_ID:-}" ]]; then
  echo "error: CLOUDFLARE_API_TOKEN and CLOUDFLARE_ACCOUNT_ID must be set" >&2
  echo "       create a token with Account > Cloudflare Pages > Edit" >&2
  exit 1
fi
if ! command -v npx >/dev/null 2>&1; then
  echo "error: 'npx' is required but was not found on PATH" >&2
  exit 1
fi

wrangler=(npx --yes "wrangler@${WRANGLER_VERSION}")

# `pages deploy` prompts for a project name/production branch when the project
# does not exist yet, which hangs or fails in non-interactive CI. Create the
# project explicitly once; existing projects are left alone.
if ! "${wrangler[@]}" pages project list 2>/dev/null \
  | grep -qE "(^|[[:space:]])${PROJECT}([[:space:]]|$)"; then
  echo "==> Creating Cloudflare Pages project ${PROJECT} (production branch: ${BRANCH})"
  "${wrangler[@]}" pages project create "$PROJECT" --production-branch "$BRANCH"
fi

echo "==> Deploying ${DIR} to Cloudflare Pages project ${PROJECT} (branch: ${BRANCH})"
"${wrangler[@]}" pages deploy "$DIR" \
  --project-name "$PROJECT" \
  --branch "$BRANCH" \
  --commit-dirty=true
