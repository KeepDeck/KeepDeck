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
import { sameCommand } from "../lifecycleSnapshot";
import type { Slot } from "../../ipc/generated/lifecycle/Slot";
import type { RunId } from "../../ipc/generated/lifecycle/RunId";
import type { PaneActions } from "../../ipc/generated/lifecycle/PaneActions";
import type { Snapshot } from "../../ipc/generated/lifecycle/Snapshot";
import type { StartView } from "../../ipc/generated/lifecycle/StartView";
import { isJsonRecord } from "@keepdeck/plugin-api";
import { wakeFailedText } from "../../presentation/lifecycleWords";
import type { AgentRunView, FailedPlan, OccupiedNote, StartupNote } from ".";

const EMPTY_VIEW: AgentRunView = {
  runningTeams: {},
  blocked: {},
  wakeFailed: {},
  lockedRoots: [],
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
  /** A new machine snapshot, which may carry just an acknowledgement. */
  machineChanged(): void;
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

// Only JSON from the lifecycle wire. Compare without serializing, sorting
// ids or constructing the render dictionaries on an acknowledgement.
// Cache the published side only. Snapshots are immutable and may be
// compared with many consecutive acknowledgements.
const fields = new WeakMap<object, string[]>();

function sameFields<T>(a: Record<string, T>, b: Record<string, T>, same: (x: T, y: T) => boolean): boolean {
  if (a === b) return true;
  let keys = fields.get(a);
  if (!keys) {
    keys = Object.keys(a);
    fields.set(a, keys);
  }
  if (keys.length !== Object.keys(b).length) return false;
  for (const id of keys) {
    if (!Object.prototype.hasOwnProperty.call(b, id) || !same(a[id], b[id])) return false;
  }
  return true;
}

function sameWire(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (Array.isArray(a)) return Array.isArray(b) && a.length === b.length && a.every((v, i) => sameWire(v, b[i]));
  return isJsonRecord(a) && isJsonRecord(b) && sameFields(a, b, sameWire);
}

function sameSlot(a: Slot, b: Slot): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === "empty" || b.kind === "empty") return true;
  return sameCommand(a.open, b.open) && (!("session" in a) || ("session" in b && a.session === b.session));
}

function sameRestart(a: PaneActions["restart"], b: PaneActions["restart"]): boolean {
  return a === b || (!!a && !!b &&
    a.instance === b.instance && a.run === b.run && a.input === b.input && a.canResume === b.canResume &&
    a.conversation?.agent === b.conversation?.agent && a.conversation?.session === b.conversation?.session &&
    sameSlot(a.slot, b.slot));
}

// Hot row of a freshly decoded snapshot. Include direct selectors such
// as reachOf even though they are not fields of AgentRunView.
function sameStart(a: StartView, b: StartView): boolean {
  return a === b || (a.status.kind === b.status.kind && a.run === b.run && a.cause === b.cause &&
    a.missingDir === b.missingDir && a.wakeFailed === b.wakeFailed && a.occupied === b.occupied &&
    a.actions.canWake === b.actions.canWake && a.actions.canStop === b.actions.canStop &&
    a.actions.suspendBlock === b.actions.suspendBlock && sameRestart(a.actions.restart, b.actions.restart) &&
    sameWire(a.failedBuild, b.failedBuild));
}

type RenderInputs = Pick<Snapshot, "starts" | "gates" | "lockedRoots">;

function sameInputs(before: RenderInputs | null, now: RenderInputs | null): boolean {
  if (before === now) return true;
  if (!before || !now || !sameWire(before.gates, now.gates) || !sameWire(before.lockedRoots, now.lockedRoots)) return false;
  const a = before.starts;
  const b = now.starts;
  // seq acknowledges facts. The permit is consumed by the start command.
  return a === b || (!!a && !!b && sameFields(a.panes, b.panes, sameStart) &&
    sameWire(a.teams, b.teams) && sameWire(a.runningTeams, b.runningTeams));
}

/**
 * `read` supplies the start views and team gates used by the UI.
 * `starts`: the machine's start views, the newest — what holds a pane down
 * for a person to act on is its, and read off it rather than mirrored: a
 * folder gone, a wake by request that failed, a conversation that may be in
 * use elsewhere.
 */
export function createRunViewStore(deck: DeckStore, read: () => RenderInputs | null): RunViewStore {
  /** Starts the person asked for, refused before the machine took them. */
  const refused = new Map<string, string>();
  /** Each pane's last plan build that failed: its attempt, and why. */
  const failures = new Map<string, { run: RunId; why: string }>();
  const startup = new Map<string, StartupNote>();
  const epochs = new Map<string, number>();
  const listeners = new Set<() => void>();
  let view: AgentRunView = EMPTY_VIEW;

  let published: RenderInputs | null = null;
  let notesChanged = false;

  function publish(inputs = read()): void {
    // The plan snapshot is read off the shared cache rather than mirrored:
    // resume and fork plans are written there by other paths, and a second
    // copy here would be a second answer to "what does this pane run".
    const specs: Record<string, SpawnPlan> = {};
    const planFailed: Record<string, FailedPlan> = {};
    const blocked: Record<string, string> = {};
    const wakeFailed: Record<string, string> = {};
    const paneActions: Record<string, PaneActions> = {};
    const occupied: Record<string, OccupiedNote> = {};
    const projection = inputs?.starts;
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
    published = inputs && { starts: inputs.starts, gates: inputs.gates, lockedRoots: inputs.lockedRoots };
    notesChanged = false;
    view = {
      runningTeams: projection?.runningTeams ?? {},
      blocked,
      // A refusal is the person's newest ask: it speaks over the machine's.
      wakeFailed: { ...wakeFailed, ...Object.fromEntries(refused) },
      lockedRoots: inputs?.lockedRoots ?? [],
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
    machineChanged() {
      const now = read();
      if (notesChanged || !sameInputs(published, now)) publish(now);
    },
    markWakeFailed: (paneId, why) => {
      refused.set(paneId, why);
    },
    notePlanFailure: (paneId, run, why) => {
      // A failure can be recorded between two equivalent snapshots.
      const was = failures.get(paneId);
      if (why === null) {
        if (failures.delete(paneId)) notesChanged = true;
      } else if (was?.run !== run || was.why !== why) {
        failures.set(paneId, { run, why });
        notesChanged = true;
      }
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
