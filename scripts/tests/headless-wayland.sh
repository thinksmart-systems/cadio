#!/bin/sh
# Launch an isolated software Wayland compositor for GTK integration tests.
# Requires Xvfb, xdotool, sway, grim, wlrctl and a non-root user. Pass the test command and args.
set -eu
# Supply a real keyboard and pointer to the nested compositor. The app itself
# receives only the Wayland display, and grim captures its compositor output.
if [ "${1:-}" != "--x11-seat" ]; then
    exec xvfb-run -a -s "-screen 0 1600x1000x24" "$0" --x11-seat "$@"
fi
shift
test "$(id -u)" -ne 0 || { echo "Run the headless compositor as an unprivileged user" >&2; exit 1; }
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
export HOME="$d/home" XDG_RUNTIME_DIR="$d/runtime" XDG_CONFIG_HOME="$d/config" XDG_DATA_HOME="$d/data"
mkdir -p "$HOME"; mkdir -m 700 "$XDG_RUNTIME_DIR"
export WLR_BACKENDS=x11 WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
cat >"$d/sway.conf" <<'EOF'
xwayland disable
output * mode 1600x1000
default_border none
default_floating_border none
seat seat0 fallback true
for_window [app_id="systems.thinksmart.cadio"] floating enable, border none, resize set 1440 900, move position 0 0
EOF
sway -c "$d/sway.conf" >"$d/sway.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || :; wait "$pid" 2>/dev/null || :; rm -rf "$d"' EXIT
for i in $(seq 1 100); do
    test -n "$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' -print -quit)" && break
    kill -0 "$pid" 2>/dev/null || { cat "$d/sway.log" >&2; exit 1; }
    sleep .05
done
export WAYLAND_DISPLAY="$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' |head -1)"
export SWAYSOCK="$(find "$XDG_RUNTIME_DIR" -type s -name 'sway-ipc*' |head -1)"
test -S "$WAYLAND_DISPLAY" && test -S "$SWAYSOCK" || { cat "$d/sway.log" >&2; exit 1; }
export CADIO_TEST_PARENT_DISPLAY="$DISPLAY"
unset DISPLAY
dbus-run-session -- "$@"
