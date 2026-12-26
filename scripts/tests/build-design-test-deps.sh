#!/usr/bin/env bash
# Generated projects compile the SDK as an external dependency in the dev profile.
set -euo pipefail

target=${1:?expected build directory}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp Cargo.lock "$work/Cargo.lock"
cargo build --offline -p cadio-design --target-dir "$target" \
  --manifest-path fixtures/design/ereader/Cargo.toml \
  --config "resolver.lockfile-path=\"$work/Cargo.lock\""
if [[ -n "${2:-}" ]]; then
  # Cargo 1.101+ consolidates fingerprints, build scripts, and dependency outputs under debug/build.
  # Include legacy debug/.fingerprint and debug/deps only when present.
  paths=()
  for dir in debug/build debug/.fingerprint debug/deps; do
    if [[ -d "$target/$dir" ]]; then
      paths+=("$dir")
    fi
  done
  if [[ ${#paths[@]} -eq 0 ]]; then
    echo "error: no Cargo build cache directories found under $target/debug" >&2
    exit 1
  fi
  tar -cf - -C "$target" "${paths[@]}" | zstd --quiet -1 -o "$2"
fi
