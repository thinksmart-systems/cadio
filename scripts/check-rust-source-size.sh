#!/usr/bin/env bash
set -euo pipefail

export LC_ALL=C

ROOT="${CADIO_QUALITY_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
BASELINE="$ROOT/scripts/rust-source-size-baseline.txt"
BASELINE_REL="scripts/rust-source-size-baseline.txt"
MAX_LINES=1500
mkdir -p "${TMPDIR:-/tmp}"
inventory="$(mktemp)"
base_baseline="$(mktemp)"
trap 'rm -f "$inventory" "$base_baseline"' EXIT

git_command=(git -C "$ROOT")
if [[ -n "${CADIO_QUALITY_GIT_DIR:-}" ]]; then
    git_command=(git --git-dir="$CADIO_QUALITY_GIT_DIR")
fi
base_ref="${CADIO_QUALITY_BASE_REF:-HEAD}"
if [[ "$base_ref" == "0000000000000000000000000000000000000000" ]]; then
    base_ref="HEAD"
fi

cd "$ROOT"
python3 -S -c '
import os, sys

def walk_rs(root):
    stack = [root]
    while stack:
        cur = stack.pop()
        with os.scandir(cur) as it:
            for entry in it:
                if entry.is_dir(follow_symlinks=False):
                    stack.append(entry.path)
                elif entry.is_file(follow_symlinks=False) and entry.name.endswith(".rs"):
                    yield entry.path.replace(os.sep, "/")

paths = sorted(walk_rs("crates"), key=lambda p: p.encode("utf-8", "surrogateescape"))
out = []
for path in paths:
    with open(path, "rb") as f:
        lines = f.read().count(b"\n")
    out.append(f"{path} {lines}\n")
sys.stdout.write("".join(out))
' > "$inventory"

awk -v max="$MAX_LINES" '
    NR == FNR {
        if ($0 ~ /^#/ || NF == 0) {
            next
        }
        limit[$1] = $2
        next
    }
    {
        path = $1
        lines = $2
        seen[path] = 1
        if (path in limit && limit[path] <= max) {
            printf "error: %s has a stale <= %d-line debt limit; remove or correct it\n", path, max > "/dev/stderr"
            failed = 1
        } else if (path in limit && lines <= max) {
            printf "error: %s is %d lines; remove its debt entry now that it is <= %d\n", path, lines, max > "/dev/stderr"
            failed = 1
        } else if (lines > max && !(path in limit)) {
            printf "error: %s is %d lines; new Rust files must be <= %d lines\n", path, lines, max > "/dev/stderr"
            failed = 1
        } else if (path in limit && lines != limit[path]) {
            printf "error: %s is %d lines but its ratchet is %d; update the baseline in the same change\n", path, lines, limit[path] > "/dev/stderr"
            failed = 1
        }
    }
    END {
        for (path in limit) {
            if (!(path in seen)) {
                printf "error: baseline entry %s no longer exists; remove it\n", path > "/dev/stderr"
                failed = 1
            }
        }
        exit failed
    }
' "$BASELINE" "$inventory"

if ! "${git_command[@]}" cat-file -e "$base_ref^{commit}" 2>/dev/null; then
    printf 'error: Rust source-size ratchet base is not a commit: %s\n' "$base_ref" >&2
    exit 1
fi

if "${git_command[@]}" cat-file -e "$base_ref:$BASELINE_REL" 2>/dev/null; then
    "${git_command[@]}" show "$base_ref:$BASELINE_REL" >"$base_baseline"
    awk -v max="$MAX_LINES" '
        NR == FNR {
            if ($0 ~ /^#/ || NF == 0) {
                next
            }
            previous[$1] = $2
            next
        }
        $0 ~ /^#/ || NF == 0 { next }
        !($1 in previous) {
            printf "error: %s is a new Rust source-size debt entry; split it to <= %d lines\n", $1, max > "/dev/stderr"
            failed = 1
            next
        }
        $2 > previous[$1] {
            printf "error: %s source-size debt grew from %d to %d lines\n", $1, previous[$1], $2 > "/dev/stderr"
            failed = 1
        }
        END { exit failed }
    ' "$base_baseline" "$BASELINE"
else
    printf 'Rust source-size ratchet baseline established relative to %s.\n' "$base_ref"
fi

printf 'Rust source-size ratchet passed (%s-line target).\n' "$MAX_LINES"
