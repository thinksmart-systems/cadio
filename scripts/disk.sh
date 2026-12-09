#!/bin/sh
# Cadio's build footprint, and the policy that keeps it small.
#
# One build directory, outside the repository, shared by the checkout and any worktree:
#   CARGO_TARGET_DIR=~/.cache/cadio-target
# A second directory is only justified while a lane is building the same crates in a
# different source tree, and it is dropped as soon as that lane is merged.
set -eu

target="${CARGO_TARGET_DIR:-$HOME/.cache/cadio-target}"

report() {
    echo "workspace: $(cd "$(dirname "$0")/.." && pwd)"
    if [ -d target ]; then
        echo "  a build directory inside the repository: $(du -sh target | cut -f1)  (stale: remove it)"
    else
        echo "  no build directory inside the repository"
    fi
    for dir in "$HOME"/.cache/cadio-target*; do
        [ -d "$dir" ] || continue
        echo "  $(du -sh "$dir" | cut -f1)	$dir"
    done
    echo "  $(df -h "$HOME" | tail -1 | awk '{print $4}') free on $HOME"
}

prune() {
    if [ -d target ]; then
        rm -rf target
        echo "removed the repository's build directory"
    fi
    # Keep the directory the current build uses; drop the others.
    kept=$(cd "$target" 2>/dev/null && pwd || echo "$target")
    for dir in "$HOME"/.cache/cadio-target*; do
        [ -d "$dir" ] || continue
        [ -f "$dir/CACHEDIR.TAG" ] || [ -f "$dir/.rustc_info.json" ] || continue
        [ "$(cd "$dir" && pwd)" = "$kept" ] && continue
        rm -rf "$dir"
        echo "removed $dir"
    done
    for scratch in "$HOME"/.cache/cadiotmp "$HOME"/.cache/cadio-tmp "$HOME"/.cache/cadio-audit-tmp; do
        [ -d "$scratch" ] && rm -rf "$scratch" && echo "removed $scratch"
    done
    # The build and the tests expect the scratch directory to exist: recreate the one the
    # justfile exports, so a prune does not turn into a broken test run.
    mkdir -p "${TMPDIR:-$HOME/.cache/cadiotmp}"
    echo "kept $kept"
}

case "${1:-report}" in
    report) report ;;
    prune) prune; report ;;
    *) echo "usage: $0 [report|prune]" >&2; exit 2 ;;
esac
