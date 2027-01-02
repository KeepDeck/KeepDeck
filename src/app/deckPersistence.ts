import { DECK_STATE_VERSION, deckImmediateKey, hydrateDeck, serializeDeck, startFromTeam, type DeckNotice, type Workspace } from "../domain/deck";
import { emptyJournal, type JournalEvent } from "../domain/journal";
import type { DeckLoad } from "../domain/lifecycle";
import type { DeckMigration } from "../ipc/generated/lifecycle/DeckMigration";
import { log } from "../ipc/log";
import {
  loadDeckState,
  quarantineDeckState,
  saveDeckState,
} from "../ipc/state";
import { createDeckActions } from "./deckActions";
import type { DeckStore } from "./deckStore";
import { initSettings } from "./settingsManager";
import { errorMessage } from "@keepdeck/plugin-api";

const SAVE_DEBOUNCE_MS = 500;
const SAVE_MAX_WAIT_MS = 2_000;

/** A close or a binding no longer represented in the deck has to reach
 * the journal before the previous durable deck can be replaced. */
function awaitsJournal(workspaces: readonly Workspace[], tail: JournalEvent[]): boolean {
  if (tail.some((event) => event.e === "wsClosing")) return true;
  const bindings = new Map<string, Set<string>>();
  for (const event of tail) {
    if (event.e !== "bound") continue;
    const { paneId, agent, sessionId } = event.record;
    const key = JSON.stringify([paneId, agent, sessionId]);
    const keys = bindings.get(event.wsId);
    if (keys) keys.add(key);
    else bindings.set(event.wsId, new Set([key]));
  }
  if (bindings.size === 0) return false;

  for (const ws of workspaces) {
    const keys = bindings.get(ws.id);
    if (!keys) continue;
    for (const pane of ws.panes) {
      if (pane.session) keys.delete(JSON.stringify([pane.id, pane.agentType, pane.session.id]));
    }
    if (keys.size === 0) bindings.delete(ws.id);
    if (bindings.size === 0) return false;
  }
  return true;
}

export interface DeckPersistenceSnapshot {
  restoring: boolean;
  /** A usable deck is loaded but this page cannot save it yet. */
  waitingForHost: boolean;
  frozen: DeckPark | null;
  /** How the deck loaded; null while it is still loading. With the deck as
   * hydrated, this is the boot snapshot the lifecycle's handshake reads. */
  load: DeckLoad | null;
  /** IDs, including archived projects, in the last confirmed deck file. */
  savedWorkspaces?: ReadonlySet<string>;
}

export type DeckPark =
  | { kind: "newer-build"; version: number; minVersion: number }
  | { kind: "unreadable" };

export interface DeckPersistence {
  getSnapshot(): DeckPersistenceSnapshot;
  subscribe(listener: () => void): () => void;
  /** The machine accepted this page. Until then even the normalizing save waits. */
  connected(): void;
  dispose(): void;
}

interface DeckWriteSnapshot extends DeckPersistenceSnapshot {
  /** The latest rejected ordinary write, until a saved revision covers it. */
  failedRevision: number | null;
}

interface DeckPersistenceOwner extends DeckPersistence {
  getSnapshot(): DeckWriteSnapshot;
  /** Expedite the current write queue for the indicated failed revision. */
  retrySave(revision: number): void;
  legacy(): boolean;
  /** The teams an older revision tied to no project folder. */
  unverified(): readonly string[];
  migrate(plan: DeckMigration): void;
  park(): void;
}

/** App-lifetime owner of deck loading, hydration and ordered durable writes.
 *
 * `onNotice` hears, as a code, what the person should know about how the
 * stored deck was read — a file older than this build reads, set aside —
 * once, on the launch that did it. `onSaved` hears the deck revision of
 * every snapshot once it is on disk. */
export function createDeckPersistence(
  deck: DeckStore,
  page: number,
  onNotice: (notice: DeckNotice) => void = () => {},
  onSaved: (revision: number) => void = () => {},
): DeckPersistenceOwner {
  const actions = createDeckActions(deck);
  const listeners = new Set<() => void>();
  let snapshot: DeckWriteSnapshot = { restoring: true, waitingForHost: false, frozen: null, load: null, failedRevision: null };
  let load: DeckLoad = "loaded";
  let loaded = false;
  let connected = false;
  let frozen = false;
  let disposed = false;
  let lastSaved: string | null = null;
  let lastImmediate: string | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let dirtySince: number | null = null;
  let saving = false;
  let docExtras: Record<string, unknown> = {};
  /** The revision and floor a newer revision wrote the stored document at,
   * kept. */
  let newer: { version: number; floor: number } | null = null;
  let serialized = serializeSnapshot();
  let legacy = false;
  let unverified: readonly string[] = [];
  let migration: { revision: number; snapshot: typeof serialized; key: string } | null = null;
  let immediate = deckImmediateKey(deck.getSnapshot());

  function emit(next: DeckWriteSnapshot): void {
    if (
      next.restoring === snapshot.restoring &&
      next.waitingForHost === snapshot.waitingForHost &&
      next.frozen === snapshot.frozen &&
      next.load === snapshot.load &&
      next.savedWorkspaces === snapshot.savedWorkspaces &&
      next.failedRevision === snapshot.failedRevision
    ) {
      return;
    }
    snapshot = next;
    for (const listener of [...listeners]) listener();
  }

  function serializeSnapshot() {
    const state = deck.getSnapshot();
    const json = serializeDeck(
      {
        workspaces: state.workspaces,
        activeId: state.activeId,
        viewByWs: state.viewByWs,
        recentTeams: state.recentTeams,
        journal: emptyJournal,
      },
      docExtras,
      newer,
    );
    // A close, unbind or switch can overtake journal_append. The previous
    // snapshot must stand until each binding absent from this one has been
    // synced. Trimming the journal outbox triggers deckChanged again.
    const awaitingAppend = awaitsJournal(state.workspaces, state.journal.tail);
    return { json, workspaces: state.workspaces, awaitingAppend };
  }

  function clearTimer(): void {
    if (timer === null) return;
    globalThis.clearTimeout(timer);
    timer = null;
  }

  function retryLater(): void {
    if (disposed || timer !== null) return;
    timer = globalThis.setTimeout(() => {
      timer = null;
      flushNow();
    }, SAVE_DEBOUNCE_MS);
  }

  function savedProjects(workspaces: readonly Workspace[]): ReadonlySet<string> {
    const previous = snapshot.savedWorkspaces;
    if (previous?.size === workspaces.length && workspaces.every((ws) => previous.has(ws.id))) return previous;
    return new Set(workspaces.map((ws) => ws.id));
  }

  function confirmSaved(revision: number, savedWorkspaces = snapshot.savedWorkspaces): void {
    onSaved(revision);
    let failedRevision = snapshot.failedRevision;
    if (snapshot.failedRevision !== null && snapshot.failedRevision <= revision) {
      if (serialized.json === lastSaved) clearTimer();
      failedRevision = null;
    }
    emit({ ...snapshot, failedRevision, savedWorkspaces });
  }

  function flushNow(): void {
    const pending = migration;
    if (disposed || frozen || (!connected && !pending)) return;
    clearTimer();
    dirtySince = null;
    const writing = pending?.snapshot ?? serialized;
    if (saving || writing.awaitingAppend) return;
    const { json: serializedAtStart, workspaces } = writing;
    const seats = workspaces.flatMap((workspace) =>
      workspace.panes.map((pane) => ({
        pane: pane.id,
        team: pane.team.teamId,
        workspace: workspace.id,
        uuid: pane.team.assignmentUuid ?? null,
      })),
    );
    const immediateAtStart = pending?.key ?? immediate;
    const revisionAtStart = pending?.revision ?? deck.revision();
    saving = true;
    void saveDeckState(serializedAtStart, page, revisionAtStart, seats).then(
      () => {
        // A migration is confirmed by the native writer's snapshot alone.
        // Never substitute a page acknowledgement for that receipt.
        if (disposed || pending) return;
        lastSaved = serializedAtStart;
        lastImmediate = immediateAtStart;
        saving = false;
        // A revision that came while it was out, writing nothing past it, is
        // on disk with it — the save that follows a change of its own may
        // never come.
        confirmSaved(!serialized.awaitingAppend && serialized.json === serializedAtStart ? deck.revision() : revisionAtStart, savedProjects(workspaces));
        if (serialized.json !== serializedAtStart) flushNow();
      },
      (error) => {
        if (disposed || pending !== migration) return;
        log.warn(
          "web:persist",
          `deck state save failed: ${errorMessage(error)}`,
        );
        saving = false;
        retryLater();
        if (!pending && !frozen) emit({ ...snapshot, failedRevision: revisionAtStart });
      },
    );
  }

  function reconcileSave(): void {
    if (!connected || !loaded || serialized.json === lastSaved || frozen || disposed) return;
    if (immediate !== lastImmediate) {
      flushNow();
      return;
    }
    const now = Date.now();
    dirtySince ??= now;
    const deadline = dirtySince + SAVE_MAX_WAIT_MS;
    const delay = Math.min(
      SAVE_DEBOUNCE_MS,
      Math.max(0, deadline - now),
    );
    clearTimer();
    timer = globalThis.setTimeout(flushNow, delay);
  }

  function deckChanged(): void {
    serialized = serializeSnapshot();
    immediate = deckImmediateKey(deck.getSnapshot());
    // A revision that writes nothing new — the file already says this deck —
    // is on disk as it stands: nothing will ever be saved to say so, and a
    // deck command answered at it would wait for that save for good.
    if (connected && loaded && !saving && !serialized.awaitingAppend && serialized.json === lastSaved && !frozen && !disposed) confirmSaved(deck.revision());
    reconcileSave();
  }

  const unsubscribeDeck = deck.subscribe(deckChanged);
  const beforeUnload = () => {
    if (loaded && serialized.json !== lastSaved) flushNow();
  };
  const browserWindow = typeof window === "undefined" ? null : window;
  browserWindow?.addEventListener("beforeunload", beforeUnload);

  void Promise.all([loadDeckState(page), initSettings()])
    .then(([json]) => {
      if (disposed || json === null) return;
      const result = hydrateDeck(json);
      if (result.kind === "incompatible") {
        log.warn(
          "web:persist",
          `deck revision ${result.version} needs a reader ≥ ${result.minVersion} — session parked, saving disabled`,
        );
        frozen = true;
        load = "newer";
        emit({
          ...snapshot,
          restoring: true,
          waitingForHost: false,
          frozen: {
            kind: "newer-build",
            version: result.version,
            minVersion: result.minVersion,
          },
          load: null,
        });
        return;
      }
      if (result.kind === "corrupt" && result.preserve) return park();
      if (result.kind === "corrupt" || result.kind === "tooOld") {
        log.error(
          "web:persist",
          result.kind === "tooOld"
            ? `deck revision ${result.version} is older than this build reads → quarantined, starting empty`
            : "deck state unusable → quarantined, starting empty",
        );
        // Waited on: whether the unreadable file was set aside is part of
        // how the deck loaded.
        return quarantineDeckState(page).then(
          () => {
            load = "quarantined";
            // Told only once the file is set aside: the notice says it was.
            if (result.kind === "tooOld") onNotice(result);
          },
          (error) => {
            // The unreadable file is still there and could not be set
            // aside: the deck is parked as a failed read is, and nothing is
            // written over it.
            frozen = true;
            load = "quarantineFailed";
            log.error(
              "web:persist",
              `quarantine itself failed: ${errorMessage(error)}`,
            );
            emit({ ...snapshot, restoring: true, waitingForHost: false, frozen: { kind: "unreadable" }, load: null });
          },
        );
      }
      docExtras = result.deck.docExtras;
      newer = result.deck.newer;
      legacy = result.deck.version < 19;
      if (result.deck.version < DECK_STATE_VERSION) {
        unverified = result.deck.state.workspaces.flatMap((ws) =>
          (ws.teams ?? []).flatMap((team) => team.location.kind === "attached" && !team.source ? [team.id] : []));
      }
      actions.hydrate(result.deck.state);
      emit({ ...snapshot, savedWorkspaces: savedProjects(result.deck.state.workspaces) });
      if (!legacy) {
        // Use the canonical form as the baseline. Cold launch drops transient
        // fields and parks panes even if nobody edited the file.
        lastSaved = serialized.json;
        lastImmediate = immediate;
      }
    })
    .catch((error) => {
      if (disposed) return;
      log.error(
        "web:persist",
        `deck state load failed → session parked, saving disabled: ${errorMessage(error)}`,
      );
      park();
    })
    .finally(() => {
      if (disposed) return;
      loaded = true;
      deckChanged();
      emit({ ...snapshot, restoring: false, waitingForHost: !connected && !frozen, load });
    });

  function park(): void {
    if (disposed || frozen) return;
    frozen = true;
    load = "readFailed";
    emit({ restoring: !loaded, waitingForHost: false, frozen: { kind: "unreadable" }, load: loaded ? load : null, failedRevision: null });
  }

  return {
    legacy: () => legacy,
    unverified: () => unverified,
    park,
    migrate(plan) {
      if (disposed || frozen || connected || migration || !loaded) return;
      const state = deck.getSnapshot();
      if (deck.revision() + 1 !== plan.revision) return park();
      const workspaces: Workspace[] = [];
      for (const ws of state.workspaces) {
        const panes: Workspace["panes"] = [];
        for (const pane of ws.panes) {
          const start = plan.starts[pane.id];
          if (!legacy && !start) {
            panes.push(pane);
            continue;
          }
          if (!start || (!legacy && (pane.start?.kind !== "unresolved" || start.kind !== "fixed"))) return park();
          if (start.kind === "unresolved") {
            const at = startFromTeam(ws, pane);
            if (at?.kind !== "fixed" || !pane.session) return park();
            panes.push({ ...pane, start: { kind: "unresolved", original: {
              agent: pane.agentType, sessionId: pane.session.id, cwd: at.cwd, branch: at.branch,
            } } });
          } else {
            panes.push({ ...pane, start: start.kind === "team" ? startFromTeam(ws, pane) : start });
          }
        }
        workspaces.push({
          ...ws, panes,
          ...(ws.teams && { teams: ws.teams.map(team => {
            const source = plan.sources[team.id];
            if (team.location.kind !== "attached" || (source === undefined && !legacy)) return team;
            return { ...team, source: source ?? null };
          }) }),
        });
      }
      actions.hydrate({ ...state, workspaces });
      if (deck.revision() !== plan.revision) return park();
      migration = { revision: plan.revision, snapshot: serialized, key: immediate };
      flushNow();
    },
    getSnapshot: () => snapshot,
    retrySave(revision) {
      if (revision !== snapshot.failedRevision || saving || serialized.json === lastSaved) return;
      flushNow();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    connected() {
      if (connected || disposed) return;
      let savedWorkspaces = snapshot.savedWorkspaces;
      if (migration) {
        clearTimer();
        lastSaved = migration.snapshot.json;
        lastImmediate = migration.key;
        savedWorkspaces = savedProjects(migration.snapshot.workspaces);
        migration = null;
        saving = false;
        legacy = false;
      }
      connected = true;
      emit({ ...snapshot, waitingForHost: false, savedWorkspaces });
      reconcileSave();
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      clearTimer();
      unsubscribeDeck();
      browserWindow?.removeEventListener("beforeunload", beforeUnload);
      listeners.clear();
    },
  };
}
