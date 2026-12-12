#!/usr/bin/env bash
# Generated projects compile the SDK as an external dependency in the dev profile.
set -euo pipefail

archive=${1:?expected output archive}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp Cargo.lock "$work/Cargo.lock"
cargo build --offline -p cadio-design --target-dir "$work/target" \
  --manifest-path fixtures/design/ereader/Cargo.toml \
  --config "resolver.lockfile-path=\"$work/Cargo.lock\""
tar -cf - -C "$work/target" debug/.fingerprint debug/build debug/deps \
  | zstd --quiet -1 -o "$archive"
