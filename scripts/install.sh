#!/bin/sh
# Bootstrap only. The verified native executable owns all installation state.
set -eu
fail() { echo "Cadio install: $*" >&2; exit 1; }
fetch() {
    curl -q -gfsSL --proto '=https' --proto-redir '=https' --connect-timeout 10 \
        --max-time "${3:-180}" --speed-limit 1024 --speed-time 60 --retry 1 -o "$2" -- "$1"
}
options() {
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --channel) channel="${2:?missing channel}"; shift ;;
            --channel=*) channel=${1#*=} ;;
            --version) pin="${2:?missing version}"; shift ;;
            --version=*) pin=${1#*=} ;;
            --local) bundle="${2:?missing bundle}"; shift ;;
            --local=*) bundle=${1#*=} ;;
            --app-dir) appdir="${2:?missing app directory}"; shift ;;
            --app-dir=*) appdir=${1#*=} ;;
            --bin-dir|--install-dir) shift ;;
            --dry-run|--check|--json|--bin-dir=*|--install-dir=*) ;;
            -h|--help)
                echo 'Usage: install.sh [--channel stable|beta] [--version VERSION | --local BUNDLE] [--app-dir DIR] [--bin-dir DIR] [--dry-run | --check] [--json]'
                exit 0 ;;
            *) fail "unknown bootstrap option: $1" ;;
        esac
        shift
    done
}
bootstrap() {
    channel='' pin='' bundle='' appdir=''
    options "$@"
    case "$(uname -s)" in
        Darwin) default=/Applications; helper=Contents/MacOS/cadio-installer; app=Cadio.app; ext=zip; os=apple-darwin ;;
        Linux) default="$HOME/.local/opt/cadio"; helper=bin/cadio-installer; app=Cadio; ext=tar.gz; os=unknown-linux-gnu ;;
        *) fail 'expected macOS or Linux' ;;
    esac
    if [ -n "$bundle" ]; then
        # --local explicitly trusts a developer-built bundle.
        exec "$bundle/$helper" "$@"
    fi
    # Both generations of the installer write a flat channel field.
    # This hint selects a feed only. The native helper validates the receipt.
    if [ -z "$channel" ]; then
        receipt=${appdir:-$default}/.cadio-install.json
        channel=stable
        if [ ! -L "$receipt" ] && [ -f "$receipt" ] &&
            grep -Eq '"channel"[[:space:]]*:[[:space:]]*"beta"' <"$receipt"; then
            channel=beta
        fi
    fi
    case "$channel" in
        stable) feed=latest.json; fallback_feed=''; source=latest/download ;;
        beta) feed=beta-v2.json; fallback_feed=beta.json; source=download/beta ;;
        *) fail 'expected stable or beta' ;;
    esac
    case "$(uname -m)" in
        arm64|aarch64) arch=aarch64 ;;
        x86_64) arch=x86_64 ;;
        *) fail 'unsupported architecture' ;;
    esac
    base=https://github.com/thinksmart-systems/cadio/releases
    if [ -n "$pin" ]; then
        pin=${pin#v}
        case "$pin" in ''|*[!0-9.beta-]*) fail 'invalid version' ;; esac
        source=download/v$pin
        if [ "$channel" = beta ]; then
            feed=beta.json
            fallback_feed=''
        fi
    fi
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/cadio-bootstrap.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' HUP INT TERM
    if [ -n "$fallback_feed" ]; then
        if ! fetch "$base/$source/$feed" "$tmp/feed" 2>/dev/null; then
            fetch "$base/$source/$fallback_feed" "$tmp/feed"
        fi
    else
        fetch "$base/$source/$feed" "$tmp/feed"
    fi
    # Only select the version from the release job's formatted feed. Neither
    # the download host nor an executable path can be supplied by metadata.
    version=$(sed -nE 's/^[[:space:]]*"version":[[:space:]]*"([0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+(\.[0-9]+)?)?)",?[[:space:]]*$/\1/p' "$tmp/feed")
    case "$version" in ''|*[!0-9.beta-]*) fail 'invalid channel manifest' ;; esac
    [ -z "$pin" ] || [ "$pin" = "$version" ] || fail 'version mismatch'
    name=cadio-$version-$arch-$os.$ext
    release=$base/download/v$version
    fetch "$release/checksums.txt" "$tmp/checksums"
    expected=$(awk -v file="$name" '$2==file && NF==2 {print $1}' "$tmp/checksums")
    [ "${#expected}" -eq 64 ] || fail "no release for $arch-$os"
    fetch "$release/$name" "$tmp/archive" 1800
    if [ "$ext" = zip ]; then
        actual=$(/usr/bin/shasum -a 256 "$tmp/archive")
    else
        actual=$(sha256sum "$tmp/archive")
    fi
    [ "${actual%% *}" = "$expected" ] || fail 'archive checksum mismatch'
    if [ "$ext" = zip ]; then
        /usr/bin/unzip -p "$tmp/archive" "$app/$helper" >"$tmp/install" || fail 'release lacks native installer'
        /usr/bin/codesign --verify --strict -R='anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists' "$tmp/install"
    else
        tar -xOzf "$tmp/archive" "$app/$helper" >"$tmp/install" || fail 'release lacks native installer'
    fi
    chmod 700 "$tmp/install"
    "$tmp/install" --bootstrap-manifest "$tmp/feed" --bootstrap-archive "$tmp/archive" "$@"
}
bootstrap "$@"
