import {
  initialDeckState,
  teamsOf,
  type DeckAction,
  type DeckState,
  type TitleAgent,
} from "../domain/deck";
import { deckTransition } from "../presentation/stage/selection";
import { sameFact, teamSourceOf } from "./lifecycle/startFacts";
import type { StartWorkspace } from "../ipc/generated/lifecycle/StartWorkspace";

export interface DeckStore {
  getSnapshot(): DeckState;
  /** The deck's revision across page reloads in this run. A deck command's answer
   * names the revision its change landed at; a save names the revision it
   * wrote — the lifecycle holds a change durable once a save reaches it. */
  revision(): number;
  /** One identity per live root, independent of how often facts are sent. */
  workspaceRoots(): ReadonlyMap<string, StartWorkspace>;
  /** Lifecycle also checks the folders of archived projects. */
  lifecycleRoots(): ReadonlyMap<string, StartWorkspace>;
  subscribe(listener: () => void): () => void;
  /** Apply one domain transition synchronously and return its resulting state. */
  dispatch(action: DeckAction): DeckState;
  /** Apply `actions` in order as one change, and return the resulting state
   * and the revision at which the batch landed:
   * the deck they make lands at one revision and listeners hear of it once,
   * so none sees a deck between them. The deck's one queue of writes lands a
   * step so — the frames it prepared are the last deck's, not those of the
   * decks on the way. */
  dispatchAll(actions: readonly DeckAction[]): { state: DeckState; revision: number };
  /** What naming a pane needs from the agent catalog, read now — the deck's
   * actions title a sealed journal record with it, as the header showed. */
  titleAgents(): readonly TitleAgent[];
}

/** The store as wiring that only watches the deck sees it: what is there
 * now, and when that changes. The report lanes and the status channel read
 * the deck and never move it, so they take this rather than the store — a
 * dispatch cannot creep into them unseen, and their tests need no stand-in
 * for one. */
export type DeckWatch = Pick<DeckStore, "getSnapshot" | "subscribe">;

/**
 * One synchronous owner for deck state. Commands need the result of a create
 * immediately (for provisioning and same-batch ID allocation), while React
 * only needs a consistent subscription. Keeping the reducer here satisfies
 * both without replaying every action through a second render-time state
 * machine. Each transition is taken with the selection it leaves settled
 * among the panes the stage shows (`deckTransition`), in the same change.
 */
export function createDeckStore(
  initialState: DeckState = initialDeckState,
  /** The live agent catalog. A deck with none names panes by what their
   * terminals said, undecorated by nothing — no glyph is stripped. */
  titleAgents: () => readonly TitleAgent[] = () => [],
  initialRevision = 0,
): DeckStore {
  let state = initialState;
  let revision = initialRevision;
  let roots = new Map<string, StartWorkspace>();
  let allRoots = new Map<string, StartWorkspace>();
  function trackRoots(deck: DeckState): void {
    const next = new Map<string, StartWorkspace>();
    const archived = new Map<string, StartWorkspace>();
    for (const [index, ws] of deck.workspaces.entries()) {
      const old = allRoots.get(ws.id);
      const known = old?.instance === ws.instance ? old : undefined;
      const same = known !== undefined && Boolean(known.archived) === Boolean(ws.archived);
      const assignedAt = same ? known.assignedAt : revision;
      const previous = state.workspaces[index];
      const unmoved = previous?.id === ws.id && previous.folders === ws.folders;
      // A folder keeps its own stamp while the project is put away and back.
      const folders = known && unmoved ? known.folders : Object.fromEntries(ws.folders.map(({ id, path }) => {
        const prior = known?.folders[id];
        return [id, prior?.cwd === path ? prior : { cwd: path, assignedAt: revision }];
      }));
      if (ws.archived) {
        archived.set(ws.id, same && unmoved ? known : {
          instance: ws.instance, archived: true, assignedAt, folders, teams: {},
        });
        continue;
      }
      if (same && unmoved && previous.teams === ws.teams) {
        next.set(ws.id, known);
        continue;
      }
      const attached = new Map<string, StartWorkspace["teams"][string]>();
      for (const team of teamsOf(ws)) {
        const { id, location } = team;
        if (location.kind !== "attached") continue;
        const prior = same ? known.teams[id] : undefined;
        const source = teamSourceOf(team);
        attached.set(id, prior?.cwd === location.cwd && sameFact(prior.source, source) ? prior : {
          cwd: location.cwd, assignedAt: revision, source,
        });
      }
      next.set(ws.id, { instance: ws.instance, assignedAt, folders, teams: Object.fromEntries(attached) });
    }
    roots = next;
    allRoots = archived.size ? new Map([...next, ...archived]) : next;
  }
  trackRoots(state);
  const listeners = new Set<() => void>();

  /** Hold `next`, if it is a change: one revision, and the listeners told. */
  const land = (next: DeckState): number => {
    if (next === state) return revision;
    const landed = ++revision;
    // A listener can dispatch again before other subscribers run. Record
    // every root change here, before either listeners or batched senders.
    if (next.workspaces !== state.workspaces) trackRoots(next);
    state = next;
    for (const listener of [...listeners]) listener();
    return landed;
  };

  return {
    getSnapshot: () => state,
    revision: () => revision,
    workspaceRoots: () => roots,
    lifecycleRoots: () => allRoots,
    titleAgents,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    dispatch(action) {
      land(deckTransition(state, action));
      return state;
    },
    dispatchAll(actions) {
      const next = actions.reduce(deckTransition, state);
      return { state: next, revision: land(next) };
    },
  };
}
