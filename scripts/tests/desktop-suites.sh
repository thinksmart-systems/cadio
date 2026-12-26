#!/usr/bin/env bash
# Compile each feature set once. Each process owns its state, display and builder lock.
set -euo pipefail

group=$1
app_target=$CARGO_TARGET_DIR
work=$(mktemp -d)
tests_json="${RUNNER_TEMP:-$work}/tests.json"
trap 'wait || true; rm -rf "$work"' EXIT
pids=()
names=()

start() {
  local name=$1
  shift
  local dir="$work/$name"
  local display=$((100 + ${#names[@]}))
  mkdir -p "$dir"
  (
    # XDG_RUNTIME_DIR takes precedence over the cache for the workbench socket.
    export CADIO_DATA_HOME="$dir" XDG_CACHE_HOME="$dir/cache" CADIO_AGENT_DIR="$dir/run"
    export CARGO_TARGET_DIR="$dir/target"
    if [[ "$name" == agent || "$name" == project-* || ( "$name" == ui && "$group" == workbench ) ]]; then
      archive="$RUNNER_TEMP/design-test-deps/design-test-deps.tar.zst"
      if [[ -f "$archive" ]]; then
        mkdir -p "$CARGO_TARGET_DIR"
        zstd -dc "$archive" | tar -xf - -C "$CARGO_TARGET_DIR" debug/.fingerprint debug/build debug/deps
      fi
    fi
    if [[ "$name" != installer && "$group" != dsl ]]; then
      cd crates/cadio-app
    fi
    if [[ "$group" != macos ]]; then
      set -- xvfb-run --server-num="$display" "$@"
    fi
    exec "$@"
  ) > "$dir.log" 2>&1 &
  pids+=("$!")
  names+=("$name")
}

# Cargo's JSON selects the executables built in this invocation, even on warm runners.
suite() {
  local name=$1 target=$2 binary
  shift 2
  binary=$(jq -ers --arg target "$target" '
    [.[] | select(.reason == "compiler-artifact" and .profile.test and .target.name == $target) | .executable]
    | if length == 1 then .[0] else error("expected one test executable for " + $target) end
  ' "$tests_json")
  start "$name" "$binary" --test-threads=1 "$@"
}

case "$group" in
  macos)
    # The fixture is a separate Cargo workspace with its own feature resolution.
    # Prepare it alongside the app so its first build does not block the UI tests.
    bash scripts/tests/build-design-test-deps.sh "$work/design/target" &
    sdk=$!
    config=(--config profile.dev.codegen-units=4 --config profile.dev.build-override.codegen-units=4
      --config profile.dev.package.png.opt-level=2)
    cargo build --workspace --offline --locked "${config[@]}"
    "$app_target/debug/cadio" --version
    cargo test --offline --locked --profile dev "${config[@]}" -p cadio-app --test gpu_display --test ui_ux \
      --no-run --message-format=json-render-diagnostics > "$tests_json"
    wait "$sdk"
    start installer python3 scripts/tests/test_installer.py
    suite surfaces gpu_display surface_display_matrix::
    suite gpu gpu_display --skip surface_display_matrix::
    suite design ui_ux native_design::
    suite workbench ui_ux gallery:: native_workbench:: --skip native_design::
    suite ui ui_ux --skip native_design:: --skip gallery:: --skip native_workbench::
    ;;
  dsl)
    goldens='test(/^dsl_golden_corpus::/)'
    tests=(cargo nextest run --binaries-metadata "$RUNNER_TEMP/dsl-binaries.json" --test-threads=1 --no-fail-fast)
    start golden "${tests[@]}" -E "$goldens"
    for batch in 1 2 3; do
      start "project-$batch" "${tests[@]}" -E "not $goldens" --partition "slice:$batch/3"
    done
    ;;
  workbench)
    suite unit cadio_app
    suite gpu gpu_display
    suite ui ui_ux --skip wave
    suite wave ui_ux wave
    ;;
  production)
    suite modeling modeling
    suite benchmarks benchmarks
    suite agent agent
    ;;
  *) echo "Unknown suite group $group" >&2; exit 2 ;;
esac

status=0
for index in "${!pids[@]}"; do
  wait "${pids[index]}" || status=$?
  name=${names[index]}
  echo "::group::$name"
  cat "$work/$name.log"
  echo "::endgroup::"
done
exit "$status"
