import {
  initialDeckState,
  teamsOf,
  type DeckAction,
  type DeckState,
  type TitleAgent,
} from "../domain/deck";
import { deckTransition } from "../presentation/stage/selection";
import type { StartWorkspace } from "../ipc/generated/lifecycle/StartWorkspace";

export interface DeckStore {
  getSnapshot(): DeckState;
  /** The deck's revision across page reloads in this run. A deck command's answer
   * names the revision its change landed at; a save names the revision it
   * wrote — the lifecycle holds a change durable once a save reaches it. */
  revision(): number;
  /** One identity per live root, independent of how often facts are sent. */
  workspaceRoots(): ReadonlyMap<string, StartWorkspace>;
  subscribe(listener: () => void): () => void;
  /** Apply one domain transition synchronously and return its resulting state. */
  dispatch(action: DeckAction): DeckState;
  /** Apply `actions` in order as one change, and return its resulting state:
   * the deck they make lands at one revision and listeners hear of it once,
   * so none sees a deck between them. The deck's one queue of writes lands a
   * step so — the frames it prepared are the last deck's, not those of the
   * decks on the way. */
  dispatchAll(actions: readonly DeckAction[]): DeckState;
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
  function trackRoots(deck: DeckState): void {
    const next = new Map<string, StartWorkspace>();
    for (const [index, ws] of deck.workspaces.entries()) {
      if (ws.archived) continue;
      const old = roots.get(ws.id);
      const same = old?.instance === ws.instance && old.cwd === ws.cwd;
      const previous = state.workspaces[index];
      if (same && previous?.id === ws.id && previous.teams === ws.teams) {
        next.set(ws.id, old);
        continue;
      }
      const attached = new Map<string, StartWorkspace["teams"][string]>();
      for (const { id, location } of teamsOf(ws)) {
        if (location.kind !== "attached") continue;
        const prior = same ? old.teams[id] : undefined;
        attached.set(id, prior?.cwd === location.cwd ? prior : { cwd: location.cwd, assignedAt: revision });
      }
      next.set(ws.id, { instance: ws.instance, cwd: ws.cwd, assignedAt: same ? old.assignedAt : revision, teams: Object.fromEntries(attached) });
    }
    roots = next;
  }
  trackRoots(state);
  const listeners = new Set<() => void>();

  /** Hold `next`, if it is a change: one revision, and the listeners told. */
  const land = (next: DeckState): DeckState => {
    if (next === state) return state;
    revision += 1;
    // A listener can dispatch again before other subscribers run. Record
    // every root change here, before either listeners or batched senders.
    if (next.workspaces !== state.workspaces) trackRoots(next);
    state = next;
    for (const listener of [...listeners]) listener();
    return state;
  };

  return {
    getSnapshot: () => state,
    revision: () => revision,
    workspaceRoots: () => roots,
    titleAgents,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    dispatch: (action) => land(deckTransition(state, action)),
    dispatchAll: (actions) => land(actions.reduce(deckTransition, state)),
  };
}
