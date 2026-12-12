#!/usr/bin/env bash
set -euo pipefail

archive="$RUNNER_TEMP/design-test-deps/design-test-deps.tar.zst"
if [[ -f "$archive" ]]; then
  mkdir -p "$CARGO_TARGET_DIR"
  zstd -dc "$archive" | tar -xf - -C "$CARGO_TARGET_DIR" debug/.fingerprint debug/build debug/deps
else
  echo 'The SDK artifact is unavailable. Cargo will compile project dependencies as needed.'
fi
