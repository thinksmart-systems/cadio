#!/bin/sh
# A package test never installs into the user's Applications, home, or runtime directory.
set -eu
[ "$#" = 1 ] || { echo "usage: $0 /path/to/Cadio.app-or-linux-bundle" >&2; exit 2; }
source_app=$(cd "$1" && pwd)
root=$(cd "$(dirname "$0")/.." && pwd)
testdir=$(mktemp -d)
trap 'rm -rf "$testdir"' EXIT
export CADIO_DATA_HOME="$testdir/data" XDG_RUNTIME_DIR="$testdir/run"
if [ "$(uname -s)" = Linux ]; then export XDG_DATA_HOME="$testdir/xdg-data" XDG_CONFIG_HOME="$testdir/xdg-config"; fi
unset CADIO_SDK_DIR CADIO_AGENT
mkdir -m 700 "$XDG_RUNTIME_DIR"
appdir="$testdir/Applications"
# TOML paths in generated projects must survive quotes and spaces in the installed SDK path.
appdir="$appdir/CAD \"Tools\""
sh "$root/scripts/install.sh" --local "$source_app" --app-dir "$appdir" --bin-dir "$testdir/bin"
cli="$testdir/bin/cadio"
test -L "$cli"
"$cli" --version
case "$(uname -s)" in
    Darwin)
        res="$source_app/Contents/Resources"
        test -x "$source_app/Contents/Resources/bin/alan"
        python3 "$root/scripts/tests/check_installed_alan.py" "$appdir/Cadio.app/Contents/Resources/bin/alan"
        env -u CADIO_AGENT_DIR -u XDG_RUNTIME_DIR -u XDG_CACHE_HOME HOME="$testdir/home" "$cli" agent status > "$testdir/status.json"
        grep -F '/Library/Caches/Cadio/run' "$testdir/status.json" >/dev/null ;;
    Linux) res="$source_app/share/cadio" ;;
    *) exit 2 ;;
esac
"$cli" update channel beta
test "$("$cli" update channel)" = beta
"$cli" update channel stable
cd "$testdir"
"$cli" init sample
[ -e "$appdir" ]
# Cargo parses the real generated manifest, so invalid escaping and checkout-dependent paths both fail.
grep -F '/Applications/CAD ' sample/Cargo.toml >/dev/null
(cd sample && cargo check --offline)
"$cli" run "$res/examples/gallery/l_bracket.cadio" > "$testdir/plan.json"
python3 -c 'import json,sys; assert json.load(open(sys.argv[1]))["ok"]' "$testdir/plan.json"
"$cli" update --local "$source_app"
test "$("$cli" update channel)" = stable
test -f sample/src/lib.rs
