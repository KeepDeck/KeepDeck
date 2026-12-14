#!/usr/bin/env bash
# Keep tar paths relative to the repository. macOS metadata is not
# needed here and must not add AppleDouble entries to dist.
set -euo pipefail
export COPYFILE_DISABLE=1
case "$2" in
  web) paths=(dist) ;;
  host) paths=(target/debug/{kd-host,plugins,licenses}) ;;
  assets) paths=(assets) ;;
  *) exit 2 ;;
esac
archive="${RUNNER_TEMP:?}/$2.tar.gz"
digest() {
  shasum -a 256 "$archive" | cut -d ' ' -f1
}
case "$1" in
  pack)
    tar -czf "$archive" "${paths[@]}"
    sha="$(git rev-parse HEAD)"
    sum="$(digest)"
    printf 'sha=%s\ndigest=%s\n' "$sha" "$sum" >> "${GITHUB_OUTPUT:?}"
    ;;
  unpack|compare)
    [[ "$3" =~ ^[a-f0-9]{64}$ && "$(digest)" == "$3" ]] || {
      echo "Invalid checksum for $2" >&2
      exit 1
    }
    if [[ "$1" == compare ]]; then
      reference="$(mktemp -d)"
      trap 'rm -rf "$reference"' EXIT
      tar -xzf "$archive" -C "$reference"
      for path in "${paths[@]}"; do diff -ru "$reference/$path" "$path"; done
    else
      for path in "${paths[@]}"; do
        if [[ -e "$path" ]]; then echo "Refusing to overlay $path" >&2; exit 1; fi
      done
      tar -xzf "$archive"
    fi
    ;;
  *) exit 2 ;;
esac
