#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

fail() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Usage: scripts/install-dev-cli.sh [OPTIONS]

Install a locally built Cadio CLI binary to ${CADIO_DEV_BIN_DIR:-$HOME/.local/bin}/cadio-dev
without touching ~/.local/bin/cadio, /Applications/Cadio.app, or user stores.

Options:
  --binary <path>   Explicit executable to install (overrides CADIO_DEV_SOURCE)
  --bin-dir <dir>   Destination bin directory (overrides CADIO_DEV_BIN_DIR)
  --build           Force rebuilding via cargo even if warm target binary exists
  --release         Use/build release profile instead of debug
  -h, --help        Show this help message
EOF
}

sha256_file() {
    if command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    elif command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        fail "neither shasum nor sha256sum is available on PATH"
    fi
}

binary_arg=""
has_binary_arg=0
bin_dir_arg=""
force_build=0
profile="${CADIO_DEV_PROFILE:-debug}"

while (($# > 0)); do
    case "$1" in
        --binary)
            (($# >= 2)) || fail "--binary requires a path argument"
            binary_arg="$2"
            has_binary_arg=1
            shift 2
            ;;
        --binary=*)
            binary_arg="${1#--binary=}"
            has_binary_arg=1
            shift
            ;;
        --bin-dir)
            (($# >= 2)) || fail "--bin-dir requires a directory argument"
            bin_dir_arg="$2"
            shift 2
            ;;
        --bin-dir=*)
            bin_dir_arg="${1#--bin-dir=}"
            shift
            ;;
        --build | --force-build)
            force_build=1
            shift
            ;;
        --release)
            profile="release"
            shift
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            fail "unknown argument: $1 (run with --help for usage)"
            ;;
    esac
done

if [[ "$profile" != "debug" && "$profile" != "release" ]]; then
    fail "CADIO_DEV_PROFILE must be debug or release (got: $profile)"
fi

if [[ -n "$bin_dir_arg" ]]; then
    install_dir="$bin_dir_arg"
elif [[ -n "${CADIO_DEV_BIN_DIR:-}" ]]; then
    install_dir="$CADIO_DEV_BIN_DIR"
else
    [[ -n "${HOME:-}" ]] || fail "HOME must be set when neither --bin-dir nor CADIO_DEV_BIN_DIR is provided"
    install_dir="$HOME/.local/bin"
fi

target_path="$install_dir/cadio-dev"
provenance_path="$install_dir/.cadio-dev-provenance.json"

if [[ -d "$target_path" || -L "$target_path" ]]; then
    fail "refusing to overwrite non-regular path at $target_path"
fi
if [[ -d "$provenance_path" || -L "$provenance_path" ]]; then
    fail "refusing to overwrite non-regular provenance path at $provenance_path"
fi

resolve_cargo_target_dir() {
    if [[ -n "${CARGO_TARGET_DIR:-}" ]]; then
        python3 -c 'import os,sys; print(os.path.abspath(sys.argv[1]))' "$CARGO_TARGET_DIR"
        return 0
    fi
    if [[ -n "${CARGO_BUILD_TARGET_DIR:-}" ]]; then
        python3 -c 'import os,sys; print(os.path.abspath(sys.argv[1]))' "$CARGO_BUILD_TARGET_DIR"
        return 0
    fi
    local meta_json resolved
    if ! meta_json="$(cd "$PROJECT_ROOT" && cargo metadata --manifest-path "$PROJECT_ROOT/Cargo.toml" --locked --offline --no-deps --format-version 1)"; then
        fail "failed to resolve Cargo target directory via cargo metadata"
    fi
    resolved="$(printf '%s' "$meta_json" | python3 -c '
import json, sys
data = json.load(sys.stdin)
td = data.get("target_directory") if isinstance(data, dict) else None
if not isinstance(td, str) or not td:
    sys.exit(1)
print(td)
')" || fail "cargo metadata did not report a valid target_directory"
    printf '%s\n' "$resolved"
}

build_cadio_cli_binary() {
    local target_dir="$1"
    local build_args=(
        build
        --manifest-path "$PROJECT_ROOT/Cargo.toml"
        --locked
        --offline
        -p cadio-app
        --bin cadio
        --target-dir "$target_dir"
        --message-format=json-render-diagnostics
    )
    if [[ "$profile" == "release" ]]; then
        build_args+=(--release)
    fi
    printf 'Building local cadio-dev binary (%s)...\n' "$profile" >&2
    local artifact_log built_bin
    artifact_log="$(mktemp "${TMPDIR:-/tmp}/cadio-dev-build-json.XXXXXX")"
    if ! (cd "$PROJECT_ROOT" && cargo "${build_args[@]}") >"$artifact_log"; then
        rm -f "$artifact_log"
        fail "cargo build failed for cadio-dev"
    fi
    if ! built_bin="$(python3 -c '
import json, sys
exes = set()
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    for line in fh:
        line = line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except Exception:
            continue
        target = msg.get("target") or {}
        if (
            msg.get("reason") == "compiler-artifact"
            and target.get("name") == "cadio"
            and isinstance(target.get("kind"), list)
            and "bin" in target["kind"]
            and isinstance(msg.get("executable"), str)
            and msg["executable"]
        ):
            exes.add(msg["executable"])
if len(exes) != 1:
    sys.stderr.write("error: Cargo did not report exactly one cadio executable\n")
    sys.exit(1)
print(next(iter(exes)))
' "$artifact_log")"; then
        rm -f "$artifact_log"
        fail "could not determine built cadio executable from Cargo output"
    fi
    rm -f "$artifact_log"
    printf '%s\n' "$built_bin"
}

source_bin=""
if [[ "$has_binary_arg" == 1 ]]; then
    [[ -n "$binary_arg" ]] || fail "--binary path must not be empty"
    source_bin="$binary_arg"
elif [[ ${CADIO_DEV_SOURCE+x} ]]; then
    [[ -n "$CADIO_DEV_SOURCE" ]] || fail "CADIO_DEV_SOURCE is set but empty"
    source_bin="$CADIO_DEV_SOURCE"
else
    target_dir="$(resolve_cargo_target_dir)"
    if [[ -n "${CARGO_BUILD_TARGET:-}" ]]; then
        candidate="$target_dir/$CARGO_BUILD_TARGET/$profile/cadio"
    else
        candidate="$target_dir/$profile/cadio"
    fi
    if [[ "$force_build" == 0 && -f "$candidate" && ! -d "$candidate" && -x "$candidate" ]]; then
        source_bin="$candidate"
    else
        source_bin="$(build_cadio_cli_binary "$target_dir")"
    fi
fi

[[ -e "$source_bin" ]] || fail "source binary does not exist: $source_bin"
[[ -f "$source_bin" && ! -d "$source_bin" ]] || fail "source binary is not a regular file: $source_bin"
[[ -x "$source_bin" ]] || fail "source binary is not executable: $source_bin"

mkdir -p "$install_dir"
install_lock="$install_dir/.cadio-dev-install.lock"
mkdir "$install_lock" 2>/dev/null \
    || fail "installation lock exists at $install_lock; stop any installer before retrying"

stage_dir=""
cleanup() {
    [[ -z "$stage_dir" ]] || rm -rf "$stage_dir"
    rmdir "$install_lock" 2>/dev/null || true
}
trap cleanup EXIT

stage_dir="$(mktemp -d "$install_dir/.cadio-dev-stage.XXXXXX")"
staged_bin="$stage_dir/cadio-dev"
staged_prov="$stage_dir/.cadio-dev-provenance.json"

cp "$source_bin" "$staged_bin"
chmod 0755 "$staged_bin"

if ! version_output="$("$staged_bin" --version 2>&1)"; then
    fail "staged cadio-dev failed --version smoke check: $version_output"
fi
version_line="$(printf '%s\n' "$version_output" | awk 'NF { print; exit }')"
[[ -n "$version_line" ]] || fail "staged cadio-dev produced empty --version output"

digest="$(sha256_file "$staged_bin")"
git_commit="$(git -C "$PROJECT_ROOT" rev-parse --short=12 HEAD 2>/dev/null || printf 'unknown')"
installed_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

CADIO_DEV_PROV_VERSION="$version_line" \
CADIO_DEV_PROV_SHA256="$digest" \
CADIO_DEV_PROV_SOURCE="$source_bin" \
CADIO_DEV_PROV_COMMIT="$git_commit" \
CADIO_DEV_PROV_TIME="$installed_at" \
    python3 -c '
import json, os, sys
payload = {
    "schema_version": 1,
    "binary": "cadio-dev",
    "version": os.environ["CADIO_DEV_PROV_VERSION"],
    "sha256": os.environ["CADIO_DEV_PROV_SHA256"],
    "source": os.environ["CADIO_DEV_PROV_SOURCE"],
    "git_commit": os.environ["CADIO_DEV_PROV_COMMIT"],
    "installed_at": os.environ["CADIO_DEV_PROV_TIME"],
}
with open(sys.argv[1], "w", encoding="utf-8") as fh:
    json.dump(payload, fh, indent=2)
    fh.write("\n")
' "$staged_prov"

# Atomic same-directory rename into place; never touches cadio or user stores.
mv -f "$staged_bin" "$target_path"
mv -f "$staged_prov" "$provenance_path"

# Post-install smoke check on the published binary.
"$target_path" --version >/dev/null || fail "installed binary failed post-install --version check: $target_path"

printf 'Installed cadio-dev (%s, sha256=%s) to %s. Installed cadio and user stores were left untouched.\n' \
    "$version_line" "${digest:0:12}" "$target_path"
