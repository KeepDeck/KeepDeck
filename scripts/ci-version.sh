#!/usr/bin/env bash
# Run only on a clean CI checkout. A queued push can be behind main, and a
# lost push response or a re-run must never apply a manual bump twice.
set -euo pipefail
: "${GITHUB_OUTPUT:?}" "${GITHUB_RUN_ID:?}" "${GITHUB_SHA:?}"
[[ "$GITHUB_RUN_ID" =~ ^[0-9]+$ && "$GITHUB_SHA" =~ ^[0-9a-f]{40}$ ]]
git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
receipt="Actions-Run: $GITHUB_RUN_ID"
plan="$(mktemp)"
trap 'rm -f "$plan"' EXIT

finish() {
  printf 'sha=%s\nrelease=%s\n' "$1" "$2" >> "$GITHUB_OUTPUT"
  exit 0
}

for attempt in 1 2 3; do
  git fetch --no-tags origin refs/heads/main
  base="$(git rev-parse FETCH_HEAD)"
  prior="$(git log --first-parent --author="41898282+github-actions" -1 --format=%H --grep="^$receipt$" "$base")"
  if [[ -n "$prior" ]]; then
    release="$(git show -s --format='%(trailers:key=Publish,valueonly)' "$prior")"
    [[ "$release" = true || "$release" = false ]]
    finish "$prior" "$release"
  fi

  git checkout --detach "$base"
  : > "$plan"
  GITHUB_OUTPUT="$plan" node scripts/version-bump.mjs "$@"
  if [[ ! -s "$plan" ]]; then
    # Another run may have accounted for this merge. Still check the push.
    [[ $# == 0 ]]
    finish "$GITHUB_SHA" false
  fi
  version="$(sed -n 's/^version=//p' "$plan")"
  release="$(sed -n 's/^release=//p' "$plan")"
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$release" =~ ^(true|false)$ ]]
  git commit -m "Bump version to $version" -m "$receipt
Publish: $release" -- src-tauri/Cargo.toml package.json Cargo.lock
  if git push origin HEAD:refs/heads/main; then
    finish "$(git rev-parse HEAD)" "$release"
  fi
  echo "Version push failed on attempt $attempt, checking main again" >&2
done
# A connection may have dropped after the final push landed.
git fetch --no-tags origin refs/heads/main
if git merge-base --is-ancestor HEAD FETCH_HEAD; then
  finish "$(git rev-parse HEAD)" "$release"
fi
exit 1
