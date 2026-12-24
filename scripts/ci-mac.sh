#!/usr/bin/env bash
# What only a Mac can check: the crates with code of their own for macOS,
# compiled, linted and tested there. Linux checks everything else (`native`
# in ci.yml). Runs in a pull request that touches such code, and in every
# release before its build.
set -euo pipefail
cd "$(dirname "$0")/.."
# The tests export the IPC types too; the checkout stays as it was.
exports="$(mktemp -d)"
trap 'rm -rf "$exports"' EXIT
export TS_RS_EXPORT_DIR="$exports"
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --no-fail-fast -p keepdeck -p keepdeck-terminal -p keepdeck-window -p keepdeck-banners -p keepdeck-pty
