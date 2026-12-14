#!/usr/bin/env bash
#
# Start-up smoke check of KeepDeck in its real window (macOS). It builds a
# debug KeepDeck from a worktree, page embedded, into a build directory of its
# own, starts it in a fresh temporary home, and waits until the page has loaded
# and the terminal display has made its start reports: the page lets the
# terminals show through (Transparency(On)), the window's scale and cell
# (Scale, CellMetrics), and layouts placed in the commit that shows their
# marker (CommitSync(Exact)) — and until the page's shell stands in the view
# of the settled window, the fact every launch of an agent waits on: the page
# laid out in the part of the window's web view the window's machine read.
# Then it stops the app with SIGTERM, which the app takes as a quit, and
# checks that it quit: it exits with status 0 within STOP_SECONDS, and nothing
# it started still runs GRACE_SECONDS after it — whatever does is named, and
# stopped all the same. Last, it removes the home.
# Tests stand in for the window and the webview; this is the one check that
# the display attaches below the real webview, that the app does not hang on
# the way, and that a signal takes the real app down its quit, leaving none of
# its processes behind.
#
# When to run it:
#   - on every update of tauri, tauri-runtime-wry, wry or tao in Cargo.lock,
#     or of @tauri-apps/cli or @tauri-apps/api in pnpm-lock.yaml: the window,
#     the webview and the threads the display's attach runs on are theirs, and
#     so is the exit a signal asks for;
#   - on every change to how the app quits: src-tauri's quit_signal.rs, or
#     what the run handler in src-tauri/src/lib.rs cleans up;
#   - at the end of every change to the terminal engine.
#
# What it never does: it never reads or writes a user's KeepDeck home
# (~/.config/keepdeck*) and never meets a running KeepDeck — every file the
# app writes, its single-instance lock included, is under KEEPDECK_HOME, a new
# directory under /tmp/kdsmoke; it stops only the process it started, by its
# PID, and the processes that one started that outlive it (a failure, see exit
# 5), each only while it is still the process it found; it sends no input; it
# never runs `tauri dev`.
#
# The person's own HOME is kept apart too: the app runs with HOME set to the
# same temporary directory, so what its start does under HOME — its plugins
# start their helpers (the codex plugin starts `codex app-server`, the codex
# CLI's own server) and read the agent CLIs' histories — meets an empty home,
# never the person's ~/.codex or ~/.claude. The build runs under the person's
# HOME: pnpm and cargo need theirs. What still leaves the machine is the
# network (the kimi plugin asks api.kimi.com for its usage).
#
# One smoke at a time: from the build to the stop it holds /tmp/kdsmoke/lock,
# its PID in it, so a smoke from another worktree neither builds over the
# binary it starts nor writes over its logs.
#
# Where things go: the build in /tmp/kdsmoke/target (seeded once by an APFS
# clone of the worktree's target), its log in /tmp/kdsmoke/build.log, the
# app's own output in /tmp/kdsmoke/run.out.
#
# Usage: scripts/smoke-window.sh [worktree]
#   worktree: a KeepDeck checkout (default: the one this script is in).
#
# Exit codes:
#   0  started as expected — the page loaded, all four reports came and the
#      shell stood in the settled window's view —
#      and quit on SIGTERM, leaving nothing it started running
#   1  it did not: the app exited, reported another transparency or commit
#      sync, or 90 s passed without every report or the shell standing in
#      the settled window's view (or the check was stopped)
#   2  usage: no such directory, or no src-tauri/tauri.conf.json in it
#   3  the build failed (the tail of its log is printed)
#   4  another smoke holds the lock (its PID is printed; a lock whose PID no
#      longer runs was left by a smoke that was killed: remove it)
#   5  it started, but its stop by SIGTERM was no quit: the app died of a
#      signal, exited with another status, did not end within STOP_SECONDS,
#      or left a process it started running GRACE_SECONDS after it (each one
#      is named, and stopped)
set -euo pipefail

readonly SMOKE=/tmp/kdsmoke
readonly TARGET="$SMOKE/target"
readonly LOCK="$SMOKE/lock"
readonly WAIT_SECONDS=90
readonly STOP_SECONDS=5
# How long what the app started may take to end on its own after the app:
# room for a command it ran (a git) to finish. The servers it started, its
# quit stops before it ends.
readonly GRACE_SECONDS=5
# What the log must say, each once at least: the page's first line, then the
# display's start reports, then the page's shell standing in the settled
# window's view — none of its launches waits forever on the window.
readonly PAGE="[webview:"
readonly TRANSPARENT="[terminal-display] Transparency(On)"
readonly SCALE="[terminal-display] Display(Scale("
readonly CELL="[terminal-display] Display(CellMetrics("
readonly EXACT="[terminal-display] Display(CommitSync(Exact))"
readonly SHELL="[web:window] the shell stands in the view of the settled window"

usage() {
  echo "usage: scripts/smoke-window.sh [worktree]" >&2
  exit 2
}

(($# <= 1)) || usage
worktree="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
[[ -d $worktree ]] || usage
worktree="$(cd "$worktree" && pwd)"
if [[ ! -f $worktree/src-tauri/tauri.conf.json ]]; then
  echo "smoke: $worktree is no KeepDeck worktree (no src-tauri/tauri.conf.json)" >&2
  exit 2
fi

pid=""
home=""
log=""
# Whether this smoke took the lock, and so lets it go.
locked=""
# Whether the app still ran when it was to stop, and so was sent SIGTERM.
stopped=""
# The app's exit status, once it is gone.
exited=""
# How the app's stop was no quit, if it was not.
unquit=""
# What the app started that still ran GRACE_SECONDS after it, stopped then:
# "pid (command line)"s.
outlived=""

# Whether process `$1` still runs; a zombie does not.
alive() {
  local state
  state="$(ps -o stat= -p "$1" 2>/dev/null)" || return 1
  [[ -n $state && $state != Z* ]]
}

# When process `$1` started, as ps says it, if it runs: what tells it from a
# process that takes its PID once it is gone. An exec keeps it, unlike the
# command.
since() {
  local at=""
  read -r at < <(ps -o lstart= -p "$1" 2>/dev/null) || true
  printf '%s' "$at"
}

# Whether process `$1`, which started at `$2`, still runs: neither a zombie
# nor another process that has taken its PID since.
runs() {
  alive "$1" && [[ "$(since "$1")" == "$2" ]]
}

# The processes `$1` started, and the ones they started, one per line: each
# one's PID and when it started.
descendants() {
  local child
  for child in $(pgrep -P "$1" 2>/dev/null || true); do
    printf '%s %s\n' "$child" "$(since "$child")"
    descendants "$child"
  done
}

# Process `$1`, which started at `$2`, stops: asked (TERM), then made to
# (KILL) after STOP_SECONDS — each only while it is still that process.
# Fails when it had to be made to.
end() {
  runs "$1" "$2" || return 0
  kill -TERM "$1" 2>/dev/null || true
  local tenths=0
  while runs "$1" "$2" && ((tenths < STOP_SECONDS * 10)); do
    sleep 0.1
    tenths=$((tenths + 1))
  done
  if runs "$1" "$2"; then
    kill -KILL "$1" 2>/dev/null || true
    return 1
  fi
}

# Of the processes in `$1` (as `descendants` lists them), the ones that still
# run, one PID per line.
running() {
  local child at
  while read -r child at; do
    if [[ -n $child ]] && runs "$child" "$at"; then
      printf '%s\n' "$child"
    fi
  done <<<"$1"
}

# The app this script started stops, by SIGTERM, which it takes as a quit,
# if it still runs: `stopped` says it did, `unquit` how the stop was no quit,
# `exited` the status the app ended with either way. Then every process it
# started — found by parent before the stop, each with when it started — has
# GRACE_SECONDS to end on its own; those still running then are named in
# `outlived` and stopped. Nothing once it is gone.
stop() {
  [[ -n $pid ]] || return 0
  local started app_since child at status=0 tenths=0
  started="$(descendants "$pid")"
  app_since="$(since "$pid")"
  if runs "$pid" "$app_since"; then
    stopped=1
    if ! end "$pid" "$app_since"; then
      unquit="it did not end within ${STOP_SECONDS} s"
    fi
  fi
  wait "$pid" 2>/dev/null || status=$?
  pid=""
  exited=$status
  if [[ -n $stopped && -z $unquit ]] && ((status > 128)); then
    unquit="it died of signal $((status - 128))"
  elif [[ -n $stopped && -z $unquit ]] && ((status != 0)); then
    unquit="it exited with status $status"
  fi
  while [[ -n "$(running "$started")" ]] && ((tenths < GRACE_SECONDS * 10)); do
    sleep 0.1
    tenths=$((tenths + 1))
  done
  while read -r child at; do
    [[ -n $child ]] || continue
    if runs "$child" "$at"; then
      outlived="$outlived $child ($(ps -o command= -p "$child" 2>/dev/null | cut -c1-100 || true))"
      end "$child" "$at" || true
    fi
  done <<<"$started"
}

# However the script ends: the app stopped, its temporary home removed, the
# lock let go if this smoke took it.
cleanup() {
  stop
  if [[ $home == "$SMOKE"/home.* ]]; then
    rm -rf "$home"
  fi
  if [[ -n $locked ]]; then
    rm -f "$LOCK"
  fi
}
trap cleanup EXIT
trap 'exit 1' INT TERM

# Whether the log has a report starting `$1` that is not `$2`.
other_than() {
  grep -F -- "$1" "$log" | grep -v -F -- "$2" >/dev/null
}

# The reports the log still lacks, one per line.
missing() {
  local line
  for line in "$PAGE" "$TRANSPARENT" "$SCALE" "$CELL" "$EXACT" "$SHELL"; do
    grep -q -F -- "$line" "$log" 2>/dev/null || printf '%s\n' "$line"
  done
}

[[ -d $SMOKE ]] || mkdir -p "$SMOKE"
# Taken whole or not at all: with noclobber the shell writes the lock only
# if no lock is there.
if ! (set -o noclobber && printf '%s\n' "$$" >"$LOCK") 2>/dev/null; then
  holder=""
  read -r holder <"$LOCK" 2>/dev/null || true
  if alive "$holder"; then
    echo "smoke: another smoke runs (pid $holder); one at a time" >&2
  else
    echo "smoke: $LOCK names pid ${holder:-none}, which no longer runs: a smoke that was killed left it; remove it" >&2
  fi
  exit 4
fi
locked=1

if [[ ! -d $TARGET ]]; then
  # Cloned, not copied (APFS), so the first build here is incremental; a
  # clone that fails leaves a build from scratch.
  if [[ -d $worktree/target ]]; then
    cp -c -R "$worktree/target" "$TARGET" 2>/dev/null || true
  fi
  mkdir -p "$TARGET"
fi

echo "smoke: building a debug KeepDeck from $worktree into $TARGET"
if ! CARGO_TARGET_DIR="$TARGET" pnpm --dir "$worktree" tauri build --debug --no-bundle \
  >"$SMOKE/build.log" 2>&1; then
  echo "smoke: the build failed ($SMOKE/build.log):" >&2
  tail -n 20 "$SMOKE/build.log" >&2
  exit 3
fi
if [[ ! -x $TARGET/debug/keepdeck ]]; then
  echo "smoke: the build left no $TARGET/debug/keepdeck" >&2
  exit 3
fi

home="$(mktemp -d "$SMOKE/home.XXXXXX")"
# Started directly, never through pnpm: its PID is the app's own. Its HOME is
# the temporary home as well, so nothing it starts meets the person's.
HOME="$home" KEEPDECK_HOME="$home" "$TARGET/debug/keepdeck" >"$SMOKE/run.out" 2>&1 &
pid=$!
log="$home/logs/keepdeck-$pid.log"
started_pid=$pid

outcome="no start in ${WAIT_SECONDS} s"
waited=0
while ((waited < WAIT_SECONDS)); do
  sleep 1
  waited=$((waited + 1))
  if ! alive "$pid"; then
    outcome="the app exited"
    break
  fi
  [[ -f $log ]] || continue
  if other_than "[terminal-display] Transparency(" "$TRANSPARENT"; then
    outcome="the page stays opaque"
    break
  fi
  if other_than "[terminal-display] Display(CommitSync(" "$EXACT"; then
    outcome="layouts are not placed in their marker's commit"
    break
  fi
  if [[ -z "$(missing)" ]]; then
    outcome="started"
    break
  fi
done

stop
if [[ -n $stopped ]]; then
  ending="stopped by SIGTERM: ${unquit:-quit}"
else
  ending="it had exited (status $exited)"
  # Gone before the stop, though it had made every report: no SIGTERM was
  # sent and no quit checked, so it is a start the app did not survive.
  if [[ $outcome == started ]]; then
    outcome="the app exited"
  fi
fi
lacking="$(missing | tr '\n' ' ')"
echo "smoke: $outcome — pid $started_pid, ${waited} s, home $home (removed)${lacking:+; missing: $lacking}; $ending${outlived:+; still running ${GRACE_SECONDS} s after it, stopped:$outlived}"
if [[ -f $log ]]; then
  # The log's own lines (not the shader sources the GPU's log spills), not
  # wgpu's or naga's, cut to a screen's width.
  { grep -E '^\[' "$log" | grep -v -E '\]\[(naga|wgpu)' | cut -c1-200 | head -n 40; } || true
fi
[[ $outcome == started ]] || exit 1
if [[ -n $unquit ]]; then
  echo "smoke: the app's stop by SIGTERM was no quit: $unquit${outlived:+; and what it started outlived it:$outlived}" >&2
  exit 5
fi
if [[ -n $outlived ]]; then
  echo "smoke: the app quit on SIGTERM, but what it started outlived it:$outlived" >&2
  exit 5
fi
