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
  tar -cf - -C "$target" debug/.fingerprint debug/build debug/deps | zstd --quiet -1 -o "$2"
fi
