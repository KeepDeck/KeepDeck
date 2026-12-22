// @ts-check
/**
 * What the pane's TUI is showing, shared between the TUI half and the server
 * half of KeepDeck's opencode plugin, on either generation (task-435,
 * task-436).
 *
 * The server plugin cannot see the TUI: `/new` and `/sessions` only move the
 * TUI's own route, and the server hears nothing (packages/tui/src/app.tsx at
 * v1.19.3). Without this the courier went on delivering into a session the
 * user had left, and the agent worked there unseen. The TUI plugin
 * (route-observer.js) watches the route and writes it here; the server
 * plugin reads it. Two separate JS isolates of one process — the server is a
 * Worker (cli/cmd/tui.ts:249-253) — so a file in the pane's bridge directory
 * is the channel, not a module variable.
 *
 * opencode 2.x splits the two halves across PROCESSES instead: the TUI
 * spawns `opencode serve` as its child, and the server plugin runs there
 * (measured on 2.1.2, task-436). The same file is the channel; what differs
 * is whose pid a trusted record carries — the reader names it (`owner`).
 *
 * The record: `{ route: "home" | "session" | "other", sessionID?, pid, at }`.
 * Rewritten on every change and once a second as a heartbeat, atomically.
 */
import { readFileSync, renameSync, watch, writeFileSync } from "node:fs";
import { isAbsolute, join } from "node:path";

// Only OPENCODE_* variables reach the Native TUI's separate JS host.
// Its sibling server uses this same directory just for routes and navigation.
export function nativeScreenDir() {
  const dir = process.env.OPENCODE_KEEPDECK_SCREEN_DIR;
  return dir && isAbsolute(dir) ? dir : undefined;
}

/**
 * The process that IS the pane's terminal, asked in the TUI or by a reporter.
 * Native runs our code in a child of its TUI — the JS host, or its private
 * server — and starts a new JS host when the old one stops answering, while
 * the TUI and its conversation go on (measured on 0.1.0-preview.6). So
 * under Native the terminal is the parent, never this process.
 */
export const terminalPid = () => (nativeScreenDir() ? process.ppid : process.pid);

export const FOREGROUND_FILE = "foreground.json";

/** How often the observer reads the TUI's route: neither opencode
 * generation tells a plugin the route changed (task-435, task-436). */
export const POLL_MS = 250;
/** How often the observer rewrites an unchanged route, so a reader can tell
 * a live TUI from one that stopped. */
export const HEARTBEAT_MS = 1_000;
/** Older than this, the TUI is not answering: trust none of it. */
export const STALE_MS = 3_000;
/** Older than this, the observer itself is gone while the process lives —
 * hold mail behind it no longer, and fall back to delivering as before it
 * existed. Waiting forever would be worse than the bug it fixes. */
export const DEAD_MS = 30_000;

/** @typedef {Record<string, unknown>} Route */
/** @typedef {{ kind: "unknown" | "stale" | "home" | "other", sessionID?: undefined } | { kind: "session", sessionID: string }} ForegroundState */

/** Write the route for this process, atomically: a reader never sees half.
 * @param {string} dir
 * @param {Route} route
 * @param {number} [now]
 * @param {number} [pid]
 */
export function writeForeground(dir, route, now = Date.now(), pid = process.pid) {
  const path = join(dir, FOREGROUND_FILE);
  const tmp = `${path}.${pid}.tmp`;
  writeFileSync(tmp, JSON.stringify({ ...route, pid, at: now }));
  renameSync(tmp, path);
}

/**
 * What the TUI is showing, as far as this process can trust it. `owner` is
 * the pid of the TUI process this one serves — its own on 1.x, its parent on
 * 2.x:
 *
 * - `unknown` — no observer is running for that TUI (no file, another
 *   process's file, or one that stopped long ago): behave as before there
 *   was one.
 * - `stale` — the observer stopped answering a moment ago: hold.
 * - `home`, `other` — no session is on screen.
 * - `session` with `sessionID`.
 * @param {string} dir
 * @param {number} [now]
 * @param {number} [owner]
 * @returns {ForegroundState}
 */
export function readForeground(dir, now = Date.now(), owner = process.pid) {
  let record;
  try {
    record = JSON.parse(readFileSync(join(dir, FOREGROUND_FILE), "utf8"));
  } catch {
    return { kind: "unknown" };
  }
  if (record?.pid !== owner || typeof record.at !== "number") return { kind: "unknown" };
  const age = now - record.at;
  if (age > DEAD_MS) return { kind: "unknown" };
  if (age > STALE_MS) return { kind: "stale" };
  if (record.route === "session" && typeof record.sessionID === "string" && record.sessionID) {
    return { kind: "session", sessionID: record.sessionID };
  }
  if (record.route === "home") return { kind: "home" };
  return { kind: "other" };
}

/** @param {Route | undefined} a @param {Route | undefined} b */
const same = (a, b) => a?.route === b?.route && a?.sessionID === b?.sessionID;

/**
 * The TUI half's watch, for either generation's TUI plugin: poll `read()` —
 * the route as the server half reads it, `{ route, sessionID? }` — and write
 * it down. Returns the stop.
 *
 * A route is written once it held for two polls in a row, so a screen the
 * TUI only passes through is not reported as somewhere the user went; an
 * unchanged one is rewritten once a heartbeat. A read that throws skips the
 * poll, and a write that fails is dropped: a pane whose route cannot be
 * written behaves as before.
 * @param {() => unknown} read
 * @param {string} dir
 * @param {() => number} [now]
 * @param {number} [owner] PID of the terminal client.
 */
export function observeRoute(read, dir, now = () => Date.now(), owner = process.pid) {
  /** @type {Route | undefined} */
  let seen; // the last route read
  /** @type {Route | undefined} */
  let held; // the route last written
  let writtenAt = 0;
  const poll = () => {
    let route;
    try {
      route = read();
    } catch {
      return;
    }
    if (!route || typeof route !== "object") return;
    const current = /** @type {Route} */ (route);
    const steady = same(current, seen);
    seen = current;
    const changed = steady && !same(current, held);
    if (!changed && (held === undefined || now() - writtenAt < HEARTBEAT_MS)) return;
    if (changed) held = current;
    if (!held) return;
    try {
      writtenAt = now();
      writeForeground(dir, held, writtenAt, owner);
    } catch {
      // Best-effort, as above.
    }
  };
  const timer = setInterval(poll, POLL_MS);
  timer.unref?.();
  return () => clearInterval(timer);
}

/** @param {ForegroundState} state */
const keyOf = (state) => `${state.kind}\0${state.sessionID ?? ""}`;

/**
 * Call `onChange(state)` whenever what the TUI shows changes — not on every
 * heartbeat. Best-effort: with no watcher the pane simply never follows the
 * TUI, which is how it behaved before.
 *
 * ANY event in the directory triggers a read, not only one naming the file:
 * Bun on macOS reports the observer's atomic write as a rename of its TMP
 * name alone (measured live, task-443) — filtering on the final name left
 * the follower deaf. Reading is cheap and deduplicated by the key. And it
 * is read once a heartbeat regardless: a TUI that stops writing produces no
 * event at all, yet it turns the route stale, then unknown.
 *
 * Returns the stop: opencode 2.x reloads a plugin in place, and a watch left
 * running would follow the screen twice.
 * @param {string} dir
 * @param {(state: ForegroundState) => void} onChange
 * @param {number} [owner]
 */
export function watchForeground(dir, onChange, owner = process.pid) {
  /** @type {string | undefined} */
  let last;
  const look = () => {
    const state = readForeground(dir, Date.now(), owner);
    const key = keyOf(state);
    if (key === last) return;
    last = key;
    onChange(state);
  };
  look();
  const timer = setInterval(look, HEARTBEAT_MS);
  timer.unref?.();
  /** @type {import("node:fs").FSWatcher | undefined} */
  let watcher;
  try {
    watcher = watch(dir, look);
    watcher.unref?.();
  } catch {
    // No watcher: the heartbeat read still follows, a second later.
  }
  return () => {
    clearInterval(timer);
    watcher?.close();
  };
}
