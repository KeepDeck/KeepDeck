import { openSession, type Session, type SpawnOptions } from "../ipc/session";
import type { CommandId } from "../ipc/generated/lifecycle/CommandId";
import type { LaunchOwner } from "../ipc/generated/lifecycle/LaunchOwner";
import type { PermitId } from "../ipc/generated/lifecycle/PermitId";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { SessionMode } from "../ipc/generated/pty/SessionMode";
import { log } from "../ipc/log";
import { errorMessage } from "@keepdeck/plugin-api";

/**
 * The owner of every live PTY session, keyed by pane id. A pane's view is
 * only a view: it attaches to its pane's session on mount and detaches on
 * unmount — the process itself lives here and dies only through an explicit
 * [`closePane`] from a deck action (close agent / close workspace).
 *
 * Why ownership is out of React: a session acquired inside an effect lives and
 * dies with the *mount*, so a dev StrictMode double-mount spawned a throwaway
 * process (same `--session-id`, briefly two live claudes), and any future
 * remount would kill a working agent. [`acquirePane`] is idempotent per
 * (pane, command, cwd) — correct under any effect ordering, with no timing
 * assumptions about React internals.
 *
 * One manager for the app, not one per workspace: pane ids are unique across
 * the deck (the lifecycle machine mints them), and the sessions machine behind
 * the IPC is already app-global. If remote hosts ever arrive, the key grows a
 * host part here. It is built by [`createPtyManager`] over the one door it
 * needs to the outside — opening a process — so a test runs the real registry
 * on its own door, instead of a copy of its rules that can drift from them.
 *
 * A process starts only through the spawn door, by the launch permit the
 * machine leased its owner ([`PaneLaunch`]): whether a pane may run is the
 * funnel's question, asked before this is reached, and the door's admission
 * answers it again at the system spawn.
 *
 * A pane's output is its terminal's, in the window's core, which keeps its
 * screen and history across a remount; none of it is kept here.
 */

/** What a pane runs — mirrors the Rust `SpawnSpec`. */
export interface PaneSpawnSpec {
  panel?: "terminal" | "worker";
  service?: SpawnOptions["service"];
  library?: SpawnOptions["library"];
  /** Program to run; omitted/null spawns the user's shell. */
  command?: string | null;
  /** Read once at spawn time; later changes never restart a live session. */
  args?: string[];
  /** Read once at spawn time, like `args`. */
  env?: [string, string][];
  envDefaults?: [string, string][];
  cwd?: string | null;
  cols: number;
  rows: number;
  /** The pane's secret, read once at spawn like `env`: the sessions machine
   * judges the pane's callers by it. */
  secret?: string;
  /** Where its output goes, for the session's life: the app's terminal core,
   * or the raw bytes to the views attached here. */
  mode: SessionMode;
  /** The model the start command asked for, and what the plan says it
   * carries: the core opens nothing when they differ. */
  modelChoice?: SpawnOptions["modelChoice"];
  modelDelivery?: SpawnOptions["modelDelivery"];
}

/** The launch lease a spawn spends: the permit the machine granted, and the
 * owner it granted it to. */
export interface PaneLaunch {
  permit: PermitId;
  owner: LaunchOwner;
  /** The machine's command that opens it, when the machine launches it:
   * what the machine's later commands name the launch by. */
  open?: CommandId;
}

/** A view's ears: everything a session reports back to its pane. */
export interface PaneSink {
  /** The PTY process ended (session stays inspectable until [`closePane`]).
   * `replayed` distinguishes the live event from [`attachPane`]'s re-announce
   * to a remounting view: the view needs both (the exit card must survive a
   * remount), but reactions that must fire once per ACTUAL death — the crash
   * notification — listen only to `replayed === false`. */
  onExit(code: number | null, replayed: boolean): void;
  /** The spawn itself failed — there is no process. Same `replayed` contract
   * as [`onExit`]: the view renders the failure either way, once-per-failure
   * reactions (the notification) listen only to `replayed === false`. */
  onSpawnError(message: string, replayed: boolean): void;
  /** The session is live: sync the PTY size to the view now. Fires on spawn
   * resolution and on attach to an already-live session. */
  onReady(): void;
  /** The program produced its first output — it has painted its first frame,
   * i.e. the CLI has actually launched (distinct from `onReady`, which only
   * means the PTY process exists). Fires once per session; a later attach to an
   * already-launched session is told immediately. A Pane session's output
   * reaches the window's terminals, never the page: its terminal says it
   * spoke ([`PtyManager.launched`]). */
  onLaunched(): void;
}

interface Entry {
  shared: boolean;
  panel?: PaneSpawnSpec["panel"];
  paneId: string;
  /** Spawn identity: command + cwd. Args/env are spawn-time-only by design
   * (resume ids go stale the moment the session runs), so they don't key. */
  key: string;
  /** The pane's session once the spawn resolved: live, or ended and kept
   * until the close lets its terminal go — an exit frees nothing. Driven
   * only while live ([`live`]). */
  session: Session | null;
  exited: { code: number | null } | null;
  /** A sink actually HEARD the exit (live or first re-announce). An exit can
   * land in the detached window between an effect's cleanup and the next
   * attach — the first attach after such a death must announce it as live
   * (once-per-death reactions run), not as a replay. */
  exitAnnounced: boolean;
  failed: string | null;
  /** [`exitAnnounced`]'s mirror for spawn failures — same detached-window
   * reasoning, same once-per-failure guarantee. */
  failedAnnounced: boolean;
  closed: boolean;
  /** The machine's command that opened it — none for a launch the page
   * made itself. */
  open: CommandId | null;
  /** The process has emitted at least one output chunk — the "CLI launched"
   * signal. Lives on the entry (not the view) so it survives a re-attach: a
   * workspace switch back to a running agent must not replay the launch
   * animation. */
  launched: boolean;
  /**
   * The tail of this session's writes — see [`PtyManager.write`].
   *
   * On the ENTRY rather than beside the map, so it dies with the session it
   * orders. A restart mints a new entry, and bytes queued for the process
   * that just retired can never be handed to the one replacing it.
   */
  writes: Promise<void>;
}

/**
 * What the app knows about a pane's process, for everything that is NOT the
 * terminal view: the card that has to say "exited", and the reconciler that
 * compares what should be running against what is.
 *
 * Read, never copied. An exit kept as component state outlived the process it
 * described — a pane that exited, was suspended and then resumed painted a
 * dead "Agent exited" veil, with a live Restart button, over a fresh terminal.
 * Derived from the session registry, the answer cannot outlive its subject:
 * [`closePane`] drops the entry, and the veil goes with it.
 */
export type PaneSessionState =
  /** No session — never started, or ended by an explicit close. */
  | { kind: "none" }
  /** The spawn is in flight; the process does not exist yet. */
  | { kind: "starting" }
  /** The process runs in `session`. */
  | { kind: "live"; session: SessionId }
  /** The process ended. Stays inspectable until [`closePane`], and so does
   * its session's terminal — none when it ended before its spawn answered. */
  | { kind: "exited"; code: number | null; session: SessionId | null }
  /** The spawn itself failed — there was never a process. */
  | { kind: "failed"; message: string };

/** The door to the sessions machine a registry opens processes through. */
export type OpenSession = typeof openSession;

/** The session registry: every pane's process, and what the app knows of it. */
export interface PtyManager {
  usesSharedService(paneId: string): boolean;
  panelOf(paneId: string): PaneSpawnSpec["panel"];
  /** This pane's process state. Stable between changes. */
  state(paneId: string): PaneSessionState;
  /** Notify on every process-state change, for any pane. */
  subscribe(listener: (paneId: string) => void): () => void;
  /** Once per new process, before any hook can ask for its context. */
  onStarting(listener: (paneId: string) => void): () => void;
  /**
   * Ensure `paneId` has a session running `spec`. Idempotent: a live (or
   * in-flight, or exited-but-not-closed) session with the same identity is
   * reused — an exited one is NOT silently respawned; restart is an explicit
   * user action ([U4]). A different identity (the pane moved cwd, e.g.
   * start-fresh after a lost worktree) closes the old session and spawns anew.
   */
  acquire(paneId: string, spec: PaneSpawnSpec, launch: PaneLaunch): void;
  /**
   * Point the pane's view at its session: the session's current state
   * (ready / exited / failed, and whether it launched) is announced.
   * Returns the detach fn for the view's cleanup — detaching leaves the
   * session running.
   *
   * Attaching BEFORE there is a session is fine and expected: the view mounts
   * when the deck renders it, the process starts when the orchestrator decides
   * it should, and neither waits for the other. The listener is simply
   * recorded and hears the session from its first event.
   */
  attach(paneId: string, sink: PaneSink): () => void;
  /**
   * Whether the pane's session has already emitted output (the CLI has
   * launched). A view reads this at mount to decide whether to open with the
   * launch overlay: a fresh (or unknown) pane hasn't launched → show it; a
   * re-attach to a running session has → skip it, no flash.
   */
  isLaunched(paneId: string): boolean;
  /**
   * `session`'s program produced its first output, as its terminal in the
   * window's core says: a Pane session's output never reaches the page, so
   * this is how its pane learns it launched — the same once-per-session
   * mark, and the same word to its view, as a Bytes session's first chunk.
   * A word that comes before the spawn's answer names a session not known
   * yet: it is kept until the spawn names it.
   */
  launched(session: SessionId): void;
  /** The pane whose session `session` is, while the registry holds it. */
  paneOf(session: SessionId): string | null;
  /** Every session the registry holds, by the pane it is the session of:
   * built in one pass, for a caller that names many sessions at once. */
  paneSessions(): ReadonlyMap<SessionId, string>;
  /** The machine's command that opened the pane's session, while the
   * registry holds it: none for a launch the page made itself, or no
   * session. */
  opened(paneId: string): CommandId | null;
  /**
   * Write keystrokes/text into the pane's PTY, IN ORDER. No-op without a live
   * session (writes racing a close are normal noise, deliberately unlogged).
   *
   * Order is not free, and nothing below this function provides it. Each
   * write is its own `session_write`, the Rust command is
   * `#[tauri::command(async)]`, so every invocation is an independent task on
   * Tauri's runtime, and they meet at a `std::sync::Mutex` around the PTY
   * writer — which is not FIFO. Whichever task reaches the lock first writes
   * first, whatever order they were issued in. Two writes issued in one
   * synchronous breath are the case that matters, because that is the shape
   * of the submit gesture: a paste and then a bare CR. Inverted, the CR spends
   * itself on an empty composer and the text arrives after it and stays —
   * which is what "the nudge is sitting in the input line" looks like from
   * the outside.
   *
   * So each write waits for the one before it. The session is captured, not
   * re-read: a write queued behind a slow one must reach the process it was
   * meant for or none at all, never the process that replaced it. A closed or
   * replaced session drops the rest of its tail instead of delivering it late
   * — `close` does not wait for this queue, and must not: one shared lock
   * across write and close is what once turned a hung agent into a pane that
   * could not be closed.
   *
   * This is ordering only. Whether the bytes were ACCEPTED is a different
   * question with a different answer, and this function still does not answer
   * it — a write into a session that is gone is silently dropped exactly as
   * it was before.
   */
  write(paneId: string, data: string): void;
  /** Sync the PTY grid to the view. Same no-op semantics as `write`. */
  resize(paneId: string, cols: number, rows: number): void;
  /**
   * Let a pane's session go: its entry, — when the process is
   * still there — a stop of that exact session, and then the release of its
   * terminal, one of the two ways a terminal's screen and history go, the end
   * of the page life that opened it the other (its exit frees nothing; a
   * session with no terminal has nothing to free). A close the
   * lifecycle runs has already stopped it through the sessions machine; this
   * drops what the page held and lets the terminal go. Every end of a pane
   * comes here. Safe on unknown/already-closed panes.
   */
  close(paneId: string): Promise<void>;
}

/** Shared so an absent pane always answers with the SAME object: consumers
 * subscribe through `useSyncExternalStore`, which re-renders forever on a
 * snapshot rebuilt at every read. */
const NO_SESSION: PaneSessionState = { kind: "none" };

function identity(spec: PaneSpawnSpec): string {
  return `${spec.command ?? ""}\u0000${spec.cwd ?? ""}`;
}

/** The session a pane may drive: its own, while its process runs. */
function live(entry: Entry): Session | null {
  return entry.exited ? null : entry.session;
}

/** Free `session`'s terminal: the pane that held it is let go. What it
 * freed is the core's to say; a release that did not go through has
 * nothing to undo. */
function release(paneId: string, session: Session): Promise<void> {
  return session.release().then(
    (released) => log.debug("web:pty", `${paneId}: release (${released})`),
    (e: unknown) => log.debug("web:pty", `${paneId}: release failed: ${errorMessage(e)}`),
  );
}

/** A session registry opening its processes through `open`. */
export function createPtyManager(open: OpenSession): PtyManager {
  const entries = new Map<string, Entry>();

  /**
   * The views listening to each pane, kept OUTSIDE the session entry.
   *
   * A view used to be reachable only through the entry, which made the order
   * of `acquire` and `attach` load-bearing: a terminal that attached first
   * found no entry, got a no-op detach, and sat empty forever. That was safe
   * only while the same effect did both. With the spawn owned by the
   * orchestrator the two happen independently, so the listener has to be
   * able to arrive first — and, having arrived, to survive the session being
   * replaced under it (a restart hands the same view a new process).
   */
  const sinks = new Map<string, PaneSink>();
  const states = new Map<string, PaneSessionState>();
  const starting = new Set<(id: string) => void>();
  const stateListeners = new Set<(paneId: string) => void>();
  /** Sessions whose terminal said they spoke before their spawn answered:
   * the spawn that names one marks its pane then. Kept only while a pane's
   * spawn is out: once none is, whatever spoke is no pane's — a plugin's
   * terminal — and is forgotten. */
  const spokeEarly = new Set<SessionId>();

  // An exited terminal still belongs to the pane until close. A late
  // spawn reply for a closed entry never acquires an address.
  const bySession = new Map<SessionId, Entry>();
  const pending = new Set<Entry>();

  /** Forget what spoke early once no pane's spawn is out. */
  function forgetEarly(): void {
    if (pending.size === 0) spokeEarly.clear();
  }

  function setSessionState(paneId: string, next: PaneSessionState): void {
    states.set(paneId, next);
    for (const listener of [...stateListeners]) listener(paneId);
  }

  function state(paneId: string): PaneSessionState {
    return states.get(paneId) ?? NO_SESSION;
  }

  function subscribe(listener: (paneId: string) => void): () => void {
    stateListeners.add(listener);
    return () => {
      stateListeners.delete(listener);
    };
  }

  function onStarting(listener: (id: string) => void) {
    starting.add(listener);
    return () => { starting.delete(listener); };
  }

  function acquire(paneId: string, spec: PaneSpawnSpec, launch: PaneLaunch): void {
    const existing = entries.get(paneId);
    if (existing && existing.key === identity(spec) && existing.failed === null) {
      return;
    }
    if (existing) void close(paneId);

    const entry: Entry = {
      shared: !!spec.service,
      panel: spec.service ? spec.panel : undefined,
      paneId,
      key: identity(spec),
      session: null,
      exited: null,
      exitAnnounced: false,
      failed: null,
      failedAnnounced: false,
      closed: false,
      open: launch.open ?? null,
      launched: false,
      writes: Promise.resolve(),
    };
    entries.set(paneId, entry);
    pending.add(entry);
    setSessionState(paneId, { kind: "starting" });
    for (const listener of [...starting]) {
      try {
        listener(paneId);
      } catch (error) {
        log.warn("web:pty", `${paneId}: start listener failed: ${errorMessage(error)}`);
      }
    }
    // These three lines — `spawn`, `spawn resolved`, `first output` — form a
    // diagnostic chain for a starting pane, and whichever one a pane's log
    // ends at names what happened. Nothing at all: the acquire never ran.
    // `spawn` alone, with no `spawn failed` after it: the spawn call never
    // settled. Through `spawn resolved`: the process exists but has printed
    // nothing — alive and stuck. All three: a healthy launch. Each fires at
    // most once per session, and none of them carries output bytes.
    log.info("web:pty", `${paneId}: spawn ${spec.command ?? "(shell)"} in ${spec.cwd ?? "(app cwd)"}`);

    open(
      {
        command: spec.command,
        ...(spec.service && { service: spec.service }),
        ...(spec.library && { library: spec.library }),
        args: spec.args,
        env: spec.env,
        envDefaults: spec.envDefaults,
        cwd: spec.cwd,
        cols: spec.cols,
        rows: spec.rows,
        secret: spec.secret,
        mode: spec.mode,
        ...(spec.modelChoice && { modelChoice: spec.modelChoice }),
        ...(spec.modelDelivery && { modelDelivery: spec.modelDelivery }),
      },
      launch.permit,
      launch.owner,
      (event) => {
        if (entry.closed) return;
        if (event.type === "output") {
          // A Bytes session's first byte: the CLI has painted. It counts the
          // terminal's bytes, not who wrote them — into a process silent so
          // far, the echo of what was typed is that first byte, and the pane
          // shows something all the same. The bytes themselves are no
          // pane's: a pane's terminal reads them in the window's core.
          if (!entry.launched) {
            log.info("web:pty", `${paneId}: first output`);
            tellLaunched(entry);
          }
        } else {
          entry.exited = { code: event.code };
          setSessionState(paneId, { kind: "exited", code: event.code, session: entry.session?.id ?? null });
          log.info("web:pty", `${paneId}: exited (code ${event.code ?? "?"})`);
          const sink = sinks.get(paneId);
          if (sink) {
            entry.exitAnnounced = true;
            sink.onExit(event.code, false);
          }
        }
      },
    )
      .then((session) => {
        if (entry.closed) {
          // The pane was closed while the spawn was in flight — stop the
          // process the moment it exists, then let its terminal go.
          void session
            .stop()
            .catch(() => {})
            .then(() => release(paneId, session));
          forgetEarly();
          return;
        }
        pending.delete(entry);
        entry.session = session;
        bySession.set(session.id, entry);
        const early = spokeEarly.delete(session.id);
        log.info("web:pty", `${paneId}: spawn resolved`);
        // An exit can land before the spawn promise settles (a process that
        // dies immediately) — the death is the later truth, so it must not be
        // undone; it learns its session.
        setSessionState(paneId, entry.exited ? { kind: "exited", code: entry.exited.code, session: session.id } : { kind: "live", session: session.id });
        sinks.get(paneId)?.onReady();
        // Its terminal may have said it spoke before the spawn answered.
        if (early && !entry.closed) launched(session.id);
        forgetEarly();
      })
      .catch((err: unknown) => {
        if (entry.closed) {
          forgetEarly();
          return;
        }
        pending.delete(entry);
        entry.failed = errorMessage(err);
        setSessionState(paneId, { kind: "failed", message: entry.failed });
        log.error("web:pty", `${paneId}: spawn failed: ${entry.failed}`);
        forgetEarly();
        const sink = sinks.get(paneId);
        if (sink) {
          entry.failedAnnounced = true;
          sink.onSpawnError(entry.failed, false);
        }
      });
  }

  function attach(paneId: string, sink: PaneSink): () => void {
    sinks.set(paneId, sink);
    const detach = () => {
      // Only detach if this sink is still the current one — a re-mount may
      // have already attached its own before the old cleanup ran.
      if (sinks.get(paneId) === sink) sinks.delete(paneId);
    };
    const entry = entries.get(paneId);
    if (!entry) return detach;
    if (entry.failed !== null) {
      // Same once-per-failure contract as exits below: a failure nobody heard
      // is live for its first listener, history for every later one.
      const replayed = entry.failedAnnounced;
      entry.failedAnnounced = true;
      sink.onSpawnError(entry.failed, replayed);
    } else if (entry.exited) {
      // A death nobody heard (it landed between detach and re-attach) is
      // announced to its first listener as LIVE; every later attach replays.
      const replayed = entry.exitAnnounced;
      entry.exitAnnounced = true;
      sink.onExit(entry.exited.code, replayed);
    }
    else if (entry.session) sink.onReady();
    // Already-launched session (re-attach): tell the view now, so it opens
    // without the launch overlay instead of flashing it again.
    if (entry.launched) sink.onLaunched();
    return detach;
  }

  function isLaunched(paneId: string): boolean {
    return entries.get(paneId)?.launched ?? false;
  }

  /** Mark `entry`'s session launched — set before its view is told, so a
   * sink that throws cannot leave a printing pane "not launched". */
  function tellLaunched(entry: Entry): void {
    entry.launched = true;
    try {
      sinks.get(entry.paneId)?.onLaunched();
    } catch (err) {
      log.error("web:pty", `${entry.paneId}: onLaunched threw: ${errorMessage(err)}`);
    }
  }

  function launched(session: SessionId): void {
    const entry = bySession.get(session);
    if (!entry) {
      // A spawn still out may be this session's: its program can speak
      // before the spawn's answer is in. With none out, it is no pane's.
      if (pending.size > 0) spokeEarly.add(session);
      return;
    }
    if (entry.launched) return;
    log.info("web:pty", `${entry.paneId}: first output`);
    tellLaunched(entry);
  }

  function paneOf(session: SessionId): string | null {
    return bySession.get(session)?.paneId ?? null;
  }

  function paneSessions(): ReadonlyMap<SessionId, string> {
    const panes = new Map<SessionId, string>();
    for (const entry of entries.values()) if (entry.session) panes.set(entry.session.id, entry.paneId);
    return panes;
  }

  function write(paneId: string, data: string): void {
    const entry = entries.get(paneId);
    const session = entry ? live(entry) : null;
    if (!entry || !session) return;
    entry.writes = entry.writes
      .then(() => {
        if (entry.closed || live(entry) !== session) return;
        return session.write(data);
      })
      .catch(() => {});
  }

  function resize(paneId: string, cols: number, rows: number): void {
    const entry = entries.get(paneId);
    const session = entry ? live(entry) : null;
    void session?.resize(cols, rows).catch(() => {});
  }

  function close(paneId: string): Promise<void> {
    const entry = entries.get(paneId);
    if (!entry) return Promise.resolve();
    entries.delete(paneId);
    if (entry.session) bySession.delete(entry.session.id);
    pending.delete(entry);
    forgetEarly();
    // The state goes with the entry: a close is what makes an exit stop being
    // the pane's current truth, and anything still showing it must stop.
    states.delete(paneId);
    for (const listener of [...stateListeners]) listener(paneId);
    entry.closed = true;
    // The listener is NOT dropped: the view outlives the session it was
    // showing, and a restart hands the same terminal the next process.
    const session = entry.session;
    const running = live(entry);
    entry.session = null;
    // No session yet: a spawn still out lets its terminal go when it lands;
    // a spawn that failed left nothing.
    if (!session) return Promise.resolve();
    log.info("web:pty", `${paneId}: close`);
    const stopped = running
      ? running.stop().then(
          () => {},
          (e: unknown) => {
            // Usually "already gone" (the process exited and reaped itself).
            log.debug("web:pty", `${paneId}: close failed: ${errorMessage(e)}`);
          },
        )
      : Promise.resolve();
    return stopped.then(() => release(paneId, session));
  }

  const opened = (paneId: string): CommandId | null => entries.get(paneId)?.open ?? null;

  const usesSharedService = (paneId: string) => entries.get(paneId)?.shared === true;
  const panelOf = (paneId: string) => entries.get(paneId)?.panel;
  return { usesSharedService, panelOf, state, subscribe, onStarting, acquire, attach, isLaunched, launched, paneOf, paneSessions, opened, write, resize, close };
}

/** The app's registry: its processes open through the sessions machine. */
const app = createPtyManager(openSession);

export const paneSessionState = app.state;
export const subscribeSessions = app.subscribe;
export const onPaneStarting = app.onStarting;
export const acquirePane = app.acquire;
export const attachPane = app.attach;
export const isPaneLaunched = app.isLaunched;
export const paneLaunched = app.launched;
export const paneOfSession = app.paneOf;
export const paneSessions = app.paneSessions;
export const paneOpened = app.opened;
export const paneUsesSharedService = app.usesSharedService;
export const panePanel = app.panelOf;

/** The session `paneId`'s program runs in, while it runs: the one whose
 * terminal takes what is written into the pane. */
export function livePaneSession(paneId: string): SessionId | null {
  const state = app.state(paneId);
  return state.kind === "live" ? state.session : null;
}
export const writePane = app.write;
export const resizePane = app.resize;
export const closePane = app.close;
