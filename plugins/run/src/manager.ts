import { errorMessage, openPluginTerminal, type PluginLogger, type PluginPorts, type PluginSessions, type PluginTerminalHandle, type WorkspaceRef } from "@keepdeck/plugin-api";
import { runSpawnOptions, sameWorkspace, type RunPreset, type RunRequest, type RunSession } from "./domain";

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

/** Where to run: the directory, and the attachment it was chosen as. */
export interface RunTarget {
  worktree: string;
  place: string;
  branch?: string;
}

/** The plugin-facing run manager: the panel drives everything through it. */
export interface RunManager {
  launchRun(
    workspace: WorkspaceRef,
    target: RunTarget,
    request: RunRequest,
  ): Promise<string>;
  stopRun(id: string): void;
  restartRun(id: string, preset?: RunPreset): Promise<void>;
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
  /** A live attempt may have a process before the host returns its handle. */
  opening?: Promise<void>;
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

  /** First launch and restart share port allocation, cancellation and all
   * terminal events. A superseded attempt can only release its handle. */
  async function start(entry: Entry, attempt: number): Promise<void> {
    const { id, worktree, workspace } = entry.session;
    const current = () => !entry.removed && entry.attempt === attempt;
    const port = await services.ports.allocate(worktree).catch((error) => {
      log.warn(`port allocation failed for ${worktree}: ${errorMessage(error)}`);
      return undefined;
    });
    if (!current()) return;
    if (entry.session.status.kind === "stopping") {
      entry.pending = false;
      update(entry, { status: { kind: "exited", code: null } });
      return;
    }
    update(entry, { port });
    if (!current()) return;
    entry.pending = false;
    log.info(`${id}: launch "${entry.session.command}" in ${worktree} (port ${port ?? "-"})`);
    entry.opening = openPluginTerminal(services.spawnTerminal, workspace, runSpawnOptions(entry.session), {
      current,
      exited(code) {
        log.info(`${id}: exited (code ${code ?? "?"})`);
        update(entry, { status: { kind: "exited", code } });
      },
      retired: (handle) => release(entry, handle),
      opened(handle) {
        entry.handle = handle;
        update(entry, { terminal: handle.id });
        if (entry.session.status.kind === "stopping") void handle.stop().catch(() => {});
      },
      failed(message) {
        log.error(`${id}: spawn failed: ${message}`);
        update(entry, { status: { kind: "failed", message } });
      },
    });
  }

  async function restartRun(id: string, preset?: RunPreset): Promise<void> {
    const entry = entries.get(id);
    if (!entry) return;
    const mine = ++entry.attempt;
    entry.pending = true;
    const old = entry.handle;
    const opening = entry.session.status.kind === "exited" ? undefined : entry.opening;
    entry.handle = null;
    // Keep the original target. Only a still-associated preset can change
    // the command; an orphan keeps the snapshot that produced its log.
    update(entry, {
      ...(preset && preset.id === entry.session.presetId && { name: preset.name, command: preset.command }),
      terminal: null,
      port: undefined,
      status: { kind: "running" },
    });
    if (old) release(entry, old);
    else if (opening) await opening;
    await entry.releasing;
    if (entry.removed || entry.attempt !== mine) return;
    await start(entry, mine);
  }

  async function launchRun(
    workspace: WorkspaceRef,
    target: RunTarget,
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
          // The folder may have been attached again since the last run.
          place: target.place,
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
        place: target.place,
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

    await start(entry, entry.attempt);
    return id;
  }

  function stopRun(id: string): void {
    const entry = entries.get(id);
    // Guard on the STATUS, not the handle: a Stop clicked in the launch→spawn
    // window (handle still null, row already "running") must not be swallowed.
    if (!entry || entry.session.status.kind !== "running") return;
    log.info(`${id}: stop`);
    update(entry, { status: { kind: "stopping" } });
    // A pending open will observe stopping as soon as the handle arrives. The log stays.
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
