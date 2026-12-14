#!/usr/bin/env bash
set -euo pipefail
cd "${RUNNER_TEMP:?}"
curl -fsSL --retry 3 -o actionlint.tar.gz https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_darwin_arm64.tar.gz
curl -fsSL --retry 3 -o shellcheck.tar.gz https://github.com/koalaman/shellcheck/releases/download/v0.11.0/shellcheck-v0.11.0.darwin.aarch64.tar.gz
shasum -a 256 -c <<'CHECKSUMS'
aba9ced2dee8d27fecca3dc7feb1a7f9a52caefa1eb46f3271ea66b6e0e6953f  actionlint.tar.gz
339b930feb1ea764467013cc1f72d09cd6b869ebf1013296ba9055ab2ffbd26f  shellcheck.tar.gz
CHECKSUMS
mkdir -p lint
tar -xzf actionlint.tar.gz -C lint actionlint
tar -xzf shellcheck.tar.gz -C lint --strip-components=1 shellcheck-v0.11.0/shellcheck
echo "$PWD/lint" >> "${GITHUB_PATH:?}"
