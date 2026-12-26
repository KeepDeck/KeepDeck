#!/usr/bin/env bash
set -euo pipefail
cd "${RUNNER_TEMP:?}"
case "$(uname -s)" in
  Darwin)
    actionlint_url="https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_darwin_arm64.tar.gz"
    shellcheck_url="https://github.com/koalaman/shellcheck/releases/download/v0.11.0/shellcheck-v0.11.0.darwin.aarch64.tar.gz"
    checksums="aba9ced2dee8d27fecca3dc7feb1a7f9a52caefa1eb46f3271ea66b6e0e6953f  actionlint.tar.gz
339b930feb1ea764467013cc1f72d09cd6b869ebf1013296ba9055ab2ffbd26f  shellcheck.tar.gz"
    ;;
  Linux)
    actionlint_url="https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_linux_amd64.tar.gz"
    shellcheck_url="https://github.com/koalaman/shellcheck/releases/download/v0.11.0/shellcheck-v0.11.0.linux.x86_64.tar.gz"
    checksums="8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8  actionlint.tar.gz
b7af85e41cc99489dcc21d66c6d5f3685138f06d34651e6d34b42ec6d54fe6f6  shellcheck.tar.gz"
    ;;
  *) exit 2 ;;
esac
curl -fsSL --retry 3 -o actionlint.tar.gz "$actionlint_url"
curl -fsSL --retry 3 -o shellcheck.tar.gz "$shellcheck_url"
if command -v sha256sum >/dev/null; then
  printf '%s\n' "$checksums" | sha256sum -c -
else
  printf '%s\n' "$checksums" | shasum -a 256 -c -
fi
mkdir -p lint
tar -xzf actionlint.tar.gz -C lint actionlint
tar -xzf shellcheck.tar.gz -C lint --strip-components=1 shellcheck-v0.11.0/shellcheck
echo "$PWD/lint" >> "${GITHUB_PATH:?}"
