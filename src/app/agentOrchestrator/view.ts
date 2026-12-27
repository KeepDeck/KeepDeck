/**
 * The render snapshot the deck reads, and the notes that go into it.
 *
 * What should happen to a pane is the machine's; this decides what the UI is
 * currently told — what the machine's start views hold a pane down for, read
 * off them, and the page's own notes. The notes live here so "drop notes
 * about panes that are gone" is one operation rather than several places
 * remembering to do it — and they stay here: every collaborator gets the
 * QUESTION it asks (`startupNote`) or the CHANGE it makes (`bumpEpoch`),
 * never the map. Handing
 * out the map hands out the ability to write it without publishing, which is
 * the one thing a render snapshot cannot survive.
 */
import type { SpawnPlan } from "../spawnSpecs";
import { peekPaneSpawnSpec } from "../spawnSpecs";
import type { DeckStore } from "../deckStore";
import type { RunId } from "../../ipc/generated/lifecycle/RunId";
import type { PaneActions } from "../../ipc/generated/lifecycle/PaneActions";
import type { StartProjection } from "../../ipc/generated/lifecycle/StartProjection";
import { wakeFailedText } from "../../presentation/lifecycleWords";
import type { AgentRunView, FailedPlan, OccupiedNote, StartupNote } from ".";

const EMPTY_VIEW: AgentRunView = {
  runningTeams: {},
  blocked: {},
  wakeFailed: {},
  paneActions: {},
  occupied: {},
  startup: {},
  specs: {},
  planFailed: {},
  epochs: {},
};

export interface RunViewStore {
  get(): AgentRunView;
  subscribe(listener: () => void): () => void;
  /** Recompute the snapshot and tell every listener. */
  publish(): void;
  /** A start the person asked for refused, with the reason its card shows. */
  markWakeFailed(paneId: string, why: string): void;
  /** Why the newest build of the pane's plan, for its attempt `run`,
   * failed — none when it gave no why or did not fail: what its card says
   * while the machine holds that attempt's wake as failed. */
  notePlanFailure(paneId: string, run: RunId, why: string | null): void;
  /** Where this pane's continuation start has got to. The note carries the
   * moment the wait began, so a terminal mounted later still counts from the
   * right one. */
  markStartup(paneId: string, note: StartupNote): void;
  /** This pane's continuation-start note, while it is waiting. */
  startupNote(paneId: string): StartupNote | null;
  /** Forget this pane's start; `true` when there was one. Narrower than
   * [`clearNotes`] on purpose — a start that came good says nothing about a
   * refusal the person was shown. */
  clearStartup(paneId: string): boolean;
  /** Forget what the page noted of the person's earlier asks for one pane —
   * not the start under way; `true` when anything was there. */
  clearNotes(paneId: string): boolean;
  /** Re-mount this pane's terminal: a restart bumps its mount generation.
   * Publishes, because a generation nobody was told about re-mounts nothing —
   * the two used to be separate lines at the one call site that needed both. */
  bumpEpoch(paneId: string): void;
  /** Drop notes about panes that are no longer in the deck; `true` when any
   * went. Ids are never reused, so without this the maps only grow. */
  forgetGone(live: Set<string>): boolean;
}

/**
 * `starts`: the machine's start views, the newest — what holds a pane down
 * for a person to act on is its, and read off it rather than mirrored: a
 * folder gone, a wake by request that failed, a conversation that may be in
 * use elsewhere.
 */
export function createRunViewStore(deck: DeckStore, starts: () => StartProjection | null): RunViewStore {
  /** Starts the person asked for, refused before the machine took them. */
  const refused = new Map<string, string>();
  /** Each pane's last plan build that failed: its attempt, and why. */
  const failures = new Map<string, { run: RunId; why: string }>();
  const startup = new Map<string, StartupNote>();
  const epochs = new Map<string, number>();
  const listeners = new Set<() => void>();
  let view: AgentRunView = EMPTY_VIEW;

  function publish(): void {
    // The plan snapshot is read off the shared cache rather than mirrored:
    // resume and fork plans are written there by other paths, and a second
    // copy here would be a second answer to "what does this pane run".
    const specs: Record<string, SpawnPlan> = {};
    const planFailed: Record<string, FailedPlan> = {};
    const blocked: Record<string, string> = {};
    const wakeFailed: Record<string, string> = {};
    const paneActions: Record<string, PaneActions> = {};
    const occupied: Record<string, OccupiedNote> = {};
    const projection = starts();
    const views = projection?.panes ?? {};
    for (const ws of deck.getSnapshot().workspaces) {
      for (const pane of ws.panes) {
        const spec = peekPaneSpawnSpec(pane.id);
        if (spec) specs[pane.id] = spec;
        const start = views[pane.id];
        if (start?.missingDir) blocked[pane.id] = start.missingDir;
        if (start) paneActions[pane.id] = start.actions;
        const failure = failures.get(pane.id);
        const why = failure && failure.run === start?.run ? failure.why : null;
        // A retry and its explanation both name the held attempt.
        if (start?.cause === "planFailed" && start.run != null) {
          planFailed[pane.id] = { run: start.run, build: start.failedBuild, ...(why && { why }) };
        }
        if (start?.wakeFailed) wakeFailed[pane.id] = wakeFailedText(start.wakeFailed, why);
        // Held only for a conversation the registry did not call free.
        if (start?.run != null && (start.occupied === "live" || start.occupied === "unknown")) {
          occupied[pane.id] = { registry: start.occupied, name: null, run: start.run };
        }
      }
    }
    view = {
      runningTeams: projection?.runningTeams ?? {},
      blocked,
      // A refusal is the person's newest ask: it speaks over the machine's.
      wakeFailed: { ...wakeFailed, ...Object.fromEntries(refused) },
      paneActions,
      occupied,
      startup: Object.fromEntries(startup),
      specs,
      planFailed,
      epochs: Object.fromEntries(epochs),
    };
    for (const listener of [...listeners]) listener();
  }

  return {
    get: () => view,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    publish,
    markWakeFailed: (paneId, why) => {
      refused.set(paneId, why);
    },
    notePlanFailure: (paneId, run, why) => {
      if (why === null) failures.delete(paneId);
      else failures.set(paneId, { run, why });
    },
    markStartup: (paneId, note) => {
      startup.set(paneId, note);
    },
    startupNote: (paneId) => startup.get(paneId) ?? null,
    clearStartup: (paneId) => startup.delete(paneId),
    clearNotes(paneId) {
      // The person asks anew: what an earlier ask's build said is not this
      // one's. A start still under way is not an ask's: its note goes when
      // its process paints or ends, asked about or not.
      let changed = failures.delete(paneId);
      changed = refused.delete(paneId) || changed;
      return changed;
    },
    bumpEpoch(paneId) {
      epochs.set(paneId, (epochs.get(paneId) ?? 0) + 1);
      publish();
    },
    forgetGone(live) {
      let dropped = false;
      for (const map of [refused, failures, startup, epochs]) {
        for (const paneId of [...map.keys()]) {
          if (!live.has(paneId)) {
            map.delete(paneId);
            dropped = true;
          }
        }
      }
      return dropped;
    },
  };
}
