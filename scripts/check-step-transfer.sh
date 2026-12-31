#!/usr/bin/env bash
# Independent STEP qualification. Requires CMake, a C++ compiler and OCCT development headers.
set -euo pipefail
cd "$(dirname "$0")/.."
if (( $# > 1 )); then echo "usage: $0 [app-modeling-test-filter]" >&2; exit 2; fi
build=$(mktemp -d "${TMPDIR:-/tmp}/cadio-step-reader.XXXXXXXX")
trap 'rm -rf "$build"' EXIT
args=()
if [[ -n "${OCCT_PREFIX:-}" ]]; then
  args+=("-DCMAKE_PREFIX_PATH=$OCCT_PREFIX")
elif [[ "$(uname -s)" == Darwin ]] && command -v brew >/dev/null; then
  args+=("-DCMAKE_PREFIX_PATH=$(brew --prefix opencascade)")
fi
cmake -S scripts/step-transfer -B "$build" "${args[@]}"
cmake --build "$build"
export CADIO_STEP_READER="$build/check-step-transfer"
if (( $# == 1 )); then
  cargo test --locked -p cadio-app --test modeling "$1" -- --test-threads=1 --nocapture
  exit
fi
cargo test --locked -p cadio-app --no-default-features --test modeling step_transfer:: -- --test-threads=1 --nocapture
cargo test --locked -p cadio-app --no-default-features --test modeling coil_spring_showcase:: -- --test-threads=1 --nocapture
cargo test --locked -p cadio-app --no-default-features --test modeling an_outline_follows_its_projected_edge -- --test-threads=1 --nocapture
cargo test --locked -p cadio-exchange --test step_revolved_solids -- --nocapture
cargo test --locked -p cadio-exchange --test step_ap242 three_level_nested_assembly_round_trips_with_composed_world_transforms -- --exact --nocapture
cargo test --locked -p cadio-exchange --test step_topo_p1 -- --nocapture
cargo test --locked -p cadio-exchange --test step_interop_corpus dirty_corpus_100:: -- --nocapture
cargo test --locked -p cadio-exchange --test wild_step_regression -- --nocapture
cargo test --locked --profile ci -p cadio-exchange --test open_hardware_step_regression -- --nocapture
cargo test --locked -p cadio-design --test configurations nested_step_keeps_mounts_and_matches_the_sku_bill -- --exact --nocapture
