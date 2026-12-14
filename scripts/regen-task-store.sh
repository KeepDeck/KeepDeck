#!/usr/bin/env bash
# Local regeneration runs just the exporters. CI supplies the fresh output
# of the workspace tests and checks it without touching the checkout.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
schema=crates/tasks/impl/src/infrastructure/store/schema.rs
types=src/ipc/generated

# Diesel silently emits a different schema without the pinned rustfmt.
if ! (cd crates/tasks/impl && rustfmt --version) >/dev/null 2>&1; then
  echo "error: rustfmt does not run here, and diesel print-schema would write an unformatted schema" >&2
  exit 1
fi

scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
(
  cd crates/tasks/impl
  diesel migration run --database-url "$scratch/schema.db" >/dev/null
  diesel print-schema --database-url "$scratch/schema.db" > "$scratch/schema.rs"
)

generated="$scratch/generated"
case "$#:${1-}" in
  0:)
    TS_RS_EXPORT_DIR="$generated" cargo test --locked --workspace --lib -- export_bindings written_beside
    ;;
  2:--check)
    # Normalize only a copy, even if a caller passed the wrong path.
    cp -R "$2" "$generated"
    ;;
  *) echo "usage: $0 [--check FRESH_EXPORT_DIRECTORY]" >&2; exit 2 ;;
esac
for group in tasks shell artifacts roles lifecycle pty terminal; do
  test -d "$generated/$group" || { echo "missing exports for $group" >&2; exit 1; }
done
# Preserve the existing whitespace convention of each generator.
perl -pi -e 's/[ \t]+$//' "$generated"/{tasks,shell,artifacts}/*.ts
# A u64 without its number annotation lies about the JS wire format.
if grep -rlw bigint "$generated"; then
  echo "error: generated bigint on the IPC wire" >&2
  exit 1
else
  [[ $? == 1 ]] || exit 1
fi
if [[ $# == 0 ]]; then
  cp "$scratch/schema.rs" "$schema"
  rsync -a --delete "$generated/" "$types/"
else
  diff -u "$schema" "$scratch/schema.rs"
  diff -ru "$types" "$generated"
fi
