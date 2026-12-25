#!/usr/bin/env bash
# Machine-wide concurrency lock for real-window macOS/desktop UI verification runs
# (nsh-desktop Invariant 5: atomic mkdir lock, stale-PID recovery, and 1m loadavg logging).
set -eu -o pipefail

LOCK_DIR="${CADIO_VERIFY_LOCK_DIR:-/tmp/cadio-verify.lock}"
LOCK_DIR_MIN_AGE_SEC=60
VERIFY_CHILD_PID=

one_min_load() {
  if sysctl -n vm.loadavg &>/dev/null; then
    sysctl -n vm.loadavg | tr -d '{}' | awk '{print $1}'
  elif [[ -r /proc/loadavg ]]; then
    awk '{print $1}' /proc/loadavg
  else
    echo "0.00"
  fi
}

lock_dir_age_sec() {
  local now mtime
  now=$(date +%s)
  if stat -c %Y "$LOCK_DIR" &>/dev/null; then
    mtime=$(stat -c %Y "$LOCK_DIR")
  else
    mtime=$(stat -f %m "$LOCK_DIR")
  fi
  echo $((now - mtime))
}

lock_holder() {
  local pid branch started
  pid=$(cat "$LOCK_DIR/pid" 2>/dev/null || echo '?')
  branch=$(cat "$LOCK_DIR/branch" 2>/dev/null || echo '?')
  started=$(cat "$LOCK_DIR/started" 2>/dev/null || echo '?')
  echo "pid ${pid} branch ${branch} since ${started}"
}

clear_stale_lock() {
  [[ -d "$LOCK_DIR" ]] || return 1

  if [[ ! -f "$LOCK_DIR/pid" ]]; then
    if [[ "$(lock_dir_age_sec)" -lt "$LOCK_DIR_MIN_AGE_SEC" ]]; then
      return 1
    fi
    echo "clearing verify lock without pid metadata (older than ${LOCK_DIR_MIN_AGE_SEC}s)"
    rm -rf "$LOCK_DIR"
    return 0
  fi

  local holder
  holder=$(cat "$LOCK_DIR/pid")
  if [[ -n "$holder" ]] && kill -0 "$holder" 2>/dev/null; then
    return 1
  fi
  echo "clearing stale verify lock (pid ${holder})"
  rm -rf "$LOCK_DIR"
  return 0
}

release_lock() {
  [[ -d "$LOCK_DIR" ]] || return 0
  [[ -f "$LOCK_DIR/pid" ]] || return 0
  [[ "$(cat "$LOCK_DIR/pid")" == "$$" ]] || return 0
  rm -f "$LOCK_DIR/pid" "$LOCK_DIR/branch" "$LOCK_DIR/started"
  rmdir "$LOCK_DIR" 2>/dev/null || true
  echo "verify lock released: $LOCK_DIR"
}

on_shell_exit() {
  release_lock
}

on_signal() {
  local sig=$1 code=$2 child
  trap - EXIT INT TERM
  child=$VERIFY_CHILD_PID
  if [[ -n "$child" ]] && kill -0 "$child" 2>/dev/null; then
    kill -s "$sig" "$child" 2>/dev/null || true
    set +e
    wait "$child" 2>/dev/null
    set -e
  fi
  release_lock
  exit "$code"
}

acquire_lock() {
  clear_stale_lock || true
  if mkdir "$LOCK_DIR" 2>/dev/null; then
    local branch
    branch=$(git branch --show-current 2>/dev/null || echo unknown)
    printf '%s\n' "$$" >"$LOCK_DIR/pid"
    printf '%s\n' "$branch" >"$LOCK_DIR/branch"
    date -u +%Y-%m-%dT%H:%M:%SZ >"$LOCK_DIR/started"
    echo "verify lock acquired: $LOCK_DIR"
    return 0
  fi
  echo "not started: verify lock is held by $(lock_holder). No process was killed."
  exit 75
}

if [[ "${CADIO_VERIFY_LOCK_SELF_TEST:-}" == "1" ]]; then
  parent=$(mktemp -d "${TMPDIR:-/tmp}/cadio-verify-lock-test.XXXXXX")
  trap 'rm -rf "$parent"' EXIT
  LOCK_DIR="$parent/lock"
  mkdir "$LOCK_DIR"
  printf '%s\n' "$$" >"$LOCK_DIR/pid"
  printf 'self-test\n' >"$LOCK_DIR/branch"
  date -u +%Y-%m-%dT%H:%M:%SZ >"$LOCK_DIR/started"
  set +e
  (acquire_lock) >/dev/null 2>&1
  held_status=$?
  set -e
  if [[ "$held_status" -ne 75 ]]; then
    echo "FAIL: expected exit 75 when lock held, got $held_status" >&2
    exit 1
  fi
  # Dead PID must be recovered cleanly.
  printf '999999\n' >"$LOCK_DIR/pid"
  (
    trap on_shell_exit EXIT
    acquire_lock >/dev/null
  )
  if [[ -d "$LOCK_DIR" ]]; then
    echo "FAIL: lock dir not released on clean exit" >&2
    exit 1
  fi
  echo "verify-lock.sh self-test passed"
  exit 0
fi

if [[ $# -eq 0 ]]; then
  echo "usage: scripts/verify-lock.sh <command> [args...]" >&2
  exit 2
fi

trap on_shell_exit EXIT
trap 'on_signal INT 130' INT
trap 'on_signal TERM 143' TERM

acquire_lock

load=$(one_min_load)
echo "verify starting: 1m loadavg=${load}"
export CADIO_VERIFY_LOCK_HELD=1
export NSH_AGENT_BACKGROUND="${NSH_AGENT_BACKGROUND:-1}"

status=0
"$@" &
VERIFY_CHILD_PID=$!
wait "$VERIFY_CHILD_PID" || status=$?
exit "$status"
