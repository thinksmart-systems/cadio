#!/usr/bin/env bash
set -euo pipefail

# Release management helper for Cadio.
# Usage:
#   ./scripts/release.sh status
#   ./scripts/release.sh stable <X.Y.Z> [--push]

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

usage() {
  cat <<'EOF'
Usage:
  scripts/release.sh status
  scripts/release.sh stable <X.Y.Z> [--push]
EOF
}

cmd="${1:-status}"
case "$cmd" in
  status)
    ver="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml","rb"))["workspace"]["package"]["version"])')"
    echo "Branch: $(git branch --show-current)"
    echo "HEAD:   $(git rev-parse --short=7 HEAD)"
    echo "Cargo:  $ver"
    echo "Tags:"
    git tag -l --sort=-v:refname | head -n 10 || true
    if command -v gh >/dev/null 2>&1; then
      echo "GitHub Releases:"
      gh release list -L 10 || true
      echo "Recent Workflows:"
      gh run list -L 5 || true
    fi
    ;;
  stable)
    shift
    version="${1:-}"
    if [ -z "$version" ]; then
      usage >&2
      exit 1
    fi
    shift
    do_push=0
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --push) do_push=1; shift ;;
        *) echo "error: unknown flag '$1'" >&2; exit 1 ;;
      esac
    done

    if ! python3 -c 'import re,sys; sys.exit(0 if re.fullmatch(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", sys.argv[1]) else 1)' "$version"; then
      echo "error: version must be strict MAJOR.MINOR.PATCH without 'v' prefix, got '$version'" >&2
      exit 1
    fi

    branch="$(git branch --show-current)"
    if [ "$branch" != "main" ]; then
      echo "error: must run from 'main' branch (current: '$branch')" >&2
      exit 1
    fi
    if [ -n "$(git status --porcelain)" ]; then
      echo "error: working tree is not clean; commit or stash changes first" >&2
      exit 1
    fi

    tag="v$version"
    if git rev-parse -q --verify "refs/tags/$tag" >/dev/null 2>&1; then
      echo "error: tag '$tag' already exists" >&2
      exit 1
    fi

    python3 - "$version" "$ROOT_DIR/Cargo.toml" <<'PY'
import pathlib, re, sys, tomllib

version, raw_path = sys.argv[1], sys.argv[2]
path = pathlib.Path(raw_path)
text = path.read_text(encoding="utf-8")

section_re = re.compile(r'(?ms)(^\[workspace\.package\]\s*\n)(.*?)(?=^\[|\Z)')
match = section_re.search(text)
if not match:
    raise SystemExit(f"missing [workspace.package] section in {path}")

body = match.group(2)
updated_body, n = re.subn(
    r'(?m)^(version\s*=\s*")([^"]+)(")',
    rf'\g<1>{version}\g<3>',
    body,
    count=1,
)
if n != 1:
    raise SystemExit(f"failed to update [workspace.package].version in {path}")

updated = text[:match.start(2)] + updated_body + text[match.end(2):]
parsed = tomllib.loads(updated)
if parsed["workspace"]["package"]["version"] != version:
    raise SystemExit(f"verification failed for [workspace.package].version in {path}")
path.write_text(updated, encoding="utf-8")
PY

    cargo update --workspace --offline
    just fmt-check
    just governance-test
    just spec-check

    git add "$ROOT_DIR/Cargo.toml" "$ROOT_DIR/Cargo.lock"
    if ! git diff --cached --quiet; then
      git commit -m "chore(release): prepare $tag"
    fi
    git tag -a "$tag" -m "Cadio $tag"
    echo "Created release tag $tag at $(git rev-parse --short=7 HEAD)"

    if [ "$do_push" -eq 1 ]; then
      git push origin main "$tag"
    else
      echo "Next step: git push origin main $tag"
    fi
    ;;
  -h|--help)
    usage
    ;;
  *)
    usage >&2
    exit 1
    ;;
esac
