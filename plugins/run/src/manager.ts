import { errorMessage, type PluginLogger, type PluginPorts, type PluginSessions, type PluginTerminalHandle, type WorkspaceRef } from "@keepdeck/plugin-api";
import { runSpawnOptions, sameWorkspace, type RunRequest, type RunSession } from "./domain";

/**
 * The owner of every run session — created PER plugin activation
 * (`createRunManager`), not a module singleton, so disabling the plugin takes
 * its sessions with it (see `stopAll`, called from `deactivate`). Sessions are
 * keyed by their own ids, join no deck state and are never persisted. React
 * reads through `useRunSessions` (a `useSyncExternalStore` bridge over
 * `subscribe`/`getSessions`).
 *
 * Each run's process runs in a terminal the host keeps and draws: the log is
 * that terminal (`RunSession.terminal`), shown by the host's terminal view.
 * The terminal outlives its program — the log stays after an exit and a
 * Stop — and is released only by its handle's `close`: a restart opens the
 * next one only once the terminals the run let go before it are released,
 * and removing a run closes its own.
 * Stopping signals the whole process group, so a stopped dev server takes its
 * `&`-children with it.
 */

/** The plugin-facing run manager: the panel drives everything through it. */
export interface RunManager {
  launchRun(
    workspace: WorkspaceRef,
    target: { worktree: string; branch?: string },
    request: RunRequest,
  ): Promise<string>;
  stopRun(id: string): void;
  restartRun(id: string): Promise<void>;
  removeRun(id: string): void;
  removeDeadRunsFor(workspace: WorkspaceRef, presetId: string): void;
  stopWorkspaceRuns(workspace: WorkspaceRef): void;
  cancelPendingOutside(workspace: WorkspaceRef): void;
  /** Deactivation: kill and forget every session (NEW vs the legacy host
   * manager, which lived for the app's whole lifetime). */
  stopAll(): void;
  getSessions(): RunSession[];
  subscribe(listener: () => void): () => void;
}

interface Entry {
  session: RunSession;
  /** The terminal of the current attempt, once its spawn answered. */
  handle: PluginTerminalHandle | null;
  /** The current spawn, or the restart that will make it: an exit or a
   * handle of any earlier one is stale, and an earlier restart gives way. */
  attempt: number;
  /** Waiting to open. Once spawnTerminal has captured the workspace,
   * switching projects must leave this process alone. */
  pending: boolean;
  /** The releases of the terminals the run let go, until they are over. */
  releasing: Promise<void>;
  /** Guards against events landing after an explicit remove. */
  removed: boolean;
}

/** What the manager runs on: the host's terminals and the port allocation. */
export interface RunManagerServices {
  spawnTerminal: NonNullable<PluginSessions["spawnTerminal"]>;
  ports: PluginPorts;
}

export function createRunManager(
  services: RunManagerServices,
  log: PluginLogger,
): RunManager {
  const entries = new Map<string, Entry>();
  const listeners = new Set<() => void>();
  let seq = 0;
  /** Stable snapshot for `useSyncExternalStore`; rebuilt only on real change. */
  let snapshot: RunSession[] = [];

  function notify(): void {
    snapshot = [...entries.values()].map((e) => e.session);
    for (const listener of [...listeners]) listener();
  }

  function update(entry: Entry, patch: Partial<RunSession>): void {
    entry.session = { ...entry.session, ...patch };
    notify();
  }

  /** Let `handle`, a terminal of `entry`'s, go: its release joins what the
   * run's next open waits for. */
  function release(entry: Entry, handle: PluginTerminalHandle): void {
    const closed = handle.close().catch(() => {});
    entry.releasing = Promise.all([entry.releasing, closed]).then(() => {});
  }

  /** Spawn (or respawn, for restart) the entry's command in a terminal of
   * its own, as the entry's next attempt. */
  function spawn(entry: Entry): void {
    const id = entry.session.id;
    if (entry.removed || !entry.pending) return;
    entry.pending = false;
    entry.attempt += 1;
    const attempt = entry.attempt;
    const current = () => !entry.removed && entry.attempt === attempt;
    void services
      .spawnTerminal(runSpawnOptions(entry.session), (code) => {
        if (!current()) return;
        log.info(`${id}: exited (code ${code ?? "?"})`);
        // The terminal stays: the log is still there to read.
        update(entry, { status: { kind: "exited", code } });
      })
      .then((handle) => {
        if (!current()) {
          // Removed, or restarted, while the spawn was in flight: nobody
          // shows this terminal — let it go.
          release(entry, handle);
          return;
        }
        entry.handle = handle;
        update(entry, { terminal: handle.id });
        // A Stop landed during the launch→spawn window, while the handle was
        // still null — honor it now that the process actually exists.
        if (entry.session.status.kind === "stopping") {
          void handle.stop().catch(() => {});
        }
      })
      .catch((e: unknown) => {
        if (!current()) return;
        const message = errorMessage(e);
        log.error(`${id}: spawn failed: ${message}`);
        update(entry, { status: { kind: "failed", message } });
      });
  }

  async function restartRun(id: string): Promise<void> {
    const entry = entries.get(id);
    if (!entry) return;
    // From here the old attempt's late word is stale, and so is any restart
    // still on its way: the newest one alone opens. The old log goes from
    // view before its terminal is released.
    const mine = ++entry.attempt;
    entry.pending = true;
    const overtaken = () => entry.removed || entry.attempt !== mine;
    const old = entry.handle;
    entry.handle = null;
    update(entry, { terminal: null });
    if (old) release(entry, old);
    // What the run let go is released before the next one opens: restarts
    // never pile terminals up, however close together.
    await entry.releasing;
    if (overtaken()) return;
    const port = await services.ports
      .allocate(entry.session.worktree)
      .catch(() => undefined);
    if (overtaken()) return;
    entry.session = {
      ...entry.session,
      port,
      status: { kind: "running" },
    };
    log.info(`${id}: restart "${entry.session.command}" (port ${port ?? "-"})`);
    notify();
    spawn(entry);
  }

  async function launchRun(
    workspace: WorkspaceRef,
    target: { worktree: string; branch?: string },
    request: RunRequest,
  ): Promise<string> {
    if (request.presetId) {
      const existing = [...entries.values()].find(
        (e) =>
          sameWorkspace(e.session.workspace, workspace) &&
          e.session.presetId === request.presetId &&
          e.session.worktree === target.worktree,
      );
      if (existing) {
        const { kind } = existing.session.status;
        if (kind === "running" || kind === "stopping") return existing.session.id;
        existing.session = {
          ...existing.session,
          name: request.name,
          command: request.command,
          ...(target.branch ? { branch: target.branch } : {}),
        };
        await restartRun(existing.session.id);
        return existing.session.id;
      }
    }
    // `rs-` namespace: preset ids are `run-N`, and the two must never collide
    // (list rows key on either — a shared namespace produced duplicate React
    // keys and phantom rows).
    const id = `rs-${++seq}`;
    const entry: Entry = {
      session: {
        id,
        workspace,
        name: request.name,
        ...(request.presetId && { presetId: request.presetId }),
        command: request.command,
        worktree: target.worktree,
        ...(target.branch && { branch: target.branch }),
        status: { kind: "running" },
        terminal: null,
      },
      handle: null,
      attempt: 0,
      pending: true,
      releasing: Promise.resolve(),
      removed: false,
    };
    // Register BEFORE the first await. The dedup scan above is synchronous, so
    // it can only see entries already in the map: with registration deferred
    // until after port allocation, two launches of the same preset raced
    // through the gap and both spawned.
    entries.set(id, entry);

    const port = await services.ports.allocate(target.worktree).catch((e) => {
      log.warn(`port allocation failed for ${target.worktree}: ${errorMessage(e)}`);
      return undefined;
    });
    if (entry.removed || entry.attempt !== 0) return id;
    if (port !== undefined) entry.session = { ...entry.session, port };

    log.info(
      `${id}: launch "${request.command}" in ${target.worktree} (port ${port ?? "-"})`,
    );
    notify();
    spawn(entry);
    return id;
  }

  function stopRun(id: string): void {
    const entry = entries.get(id);
    // Guard on the STATUS, not the handle: a Stop clicked in the launch→spawn
    // window (handle still null, row already "running") must not be swallowed.
    if (!entry || entry.session.status.kind !== "running") return;
    log.info(`${id}: stop`);
    update(entry, { status: { kind: "stopping" } });
    // Stop now if the process exists; otherwise the spawn .then sees the
    // stopping status and stops it the moment it arrives. The log stays.
    if (entry.handle) void entry.handle.stop().catch(() => {});
  }

  function removeRun(id: string): void {
    const entry = entries.get(id);
    if (!entry) return;
    entry.removed = true;
    const handle = entry.handle;
    entry.handle = null;
    if (handle) {
      log.info(`${id}: remove`);
      release(entry, handle);
    }
    entries.delete(id);
    notify();
  }

  function removeDeadRunsFor(
    workspace: WorkspaceRef,
    presetId: string,
  ): void {
    for (const entry of [...entries.values()]) {
      const s = entry.session;
      if (
        sameWorkspace(s.workspace, workspace) &&
        s.presetId === presetId &&
        (s.status.kind === "exited" || s.status.kind === "failed")
      ) {
        removeRun(s.id);
      }
    }
  }

  function stopWorkspaceRuns(workspace: WorkspaceRef): void {
    for (const entry of [...entries.values()]) {
      if (sameWorkspace(entry.session.workspace, workspace))
        removeRun(entry.session.id);
    }
  }

  function stopAll(): void {
    for (const id of [...entries.keys()]) removeRun(id);
    listeners.clear();
    seq = 0;
    snapshot = [];
  }

  return {
    launchRun,
    stopRun,
    restartRun,
    removeRun,
    removeDeadRunsFor,
    stopWorkspaceRuns,
    cancelPendingOutside(workspace) {
      // The host chooses the active workspace when spawnTerminal is called.
      // An earlier attempt awaiting its port cannot cross that boundary.
      for (const entry of entries.values()) {
        if (entry.pending && !sameWorkspace(entry.session.workspace, workspace)) removeRun(entry.session.id);
      }
    },
    stopAll,
    getSessions: () => snapshot,
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
