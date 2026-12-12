#!/usr/bin/env bash
# Build the selected native suite once and isolate its test processes.
set -euo pipefail

mode=$1
feature=$2
suite=$3
test_cmd=(cargo test --offline --locked --profile ci -p cadio-app --no-default-features --features "$feature" --test "$suite")
if [[ "$feature" == nsh-workbench ]]; then
  # The mounted suites spend more time compiling the kernel than running it on macOS.
  test_cmd+=(
    --config 'profile.ci.package.cadio-kernel.opt-level=0'
    --config 'profile.ci.codegen-units=4'
    --config 'profile.ci.build-override.codegen-units=4'
  )
fi
case "$mode" in
  build) exec "${test_cmd[@]}" --no-run ;;
  test) ;;
  *) echo "Unknown native test operation $mode" >&2; exit 2 ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
pids=()
logs=()
run_batch() {
  local name=$1
  shift
  mkdir "$work/$name"
  CADIO_DATA_HOME="$work/$name" XDG_CACHE_HOME="$work/$name/cache" "${test_cmd[@]}" -- --test-threads=1 "$@" > "$work/$name.log" 2>&1 &
  pids+=("$!")
  logs+=("$work/$name.log")
}

case "$suite" in
  ui_ux)
    run_batch design native_design::
    run_batch workbench gallery:: native_workbench:: --skip native_design::
    run_batch remaining --skip native_design:: --skip gallery:: --skip native_workbench::
    ;;
  gpu_display)
    run_batch surfaces surface_display_matrix::
    run_batch remaining --skip surface_display_matrix::
    ;;
  *) echo "Unknown native suite $suite" >&2; exit 2 ;;
esac

status=0
for index in "${!pids[@]}"; do
  wait "${pids[$index]}" || status=$?
  cat "${logs[$index]}"
done
exit "$status"
