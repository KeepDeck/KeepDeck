/**
 * The deck's one queue of writes: its writers write through it, one step at
 * a time, and a step writes the deck only once the frames of the deck it
 * makes are in.
 *
 * A step plans its write on a draft — a store of its own over the deck as it
 * stands, keeping each transition that changed it — and prepares the frames
 * of the draft's deck. A check that guards a write holds only if nothing
 * writes between the check and the write: so the steps go one at a time, a
 * deck written past the queue while a step waited (a selection, a name, the
 * dock) has the step planned again on it, and the transitions kept land in
 * the same synchronous run as the check that the deck is still the one
 * planned on — all of them as one change of the store, so its listeners hear
 * only of the deck they make, never of one on the way, whose frame was not
 * prepared. They carry their own stamps, so the deck they make is the
 * draft's, whose frames are in.
 *
 * A step that seats a fork tells the arrangement of its arrival — right
 * after its source — once its plan is made, and waits for the answer: on
 * disk, or why not. Only then are the frames of the draft's deck prepared,
 * so they are laid in a shape that holds the fork after its source; and
 * the arrival, when the machine could write it, is on disk before the deck
 * that seats the fork is: a crash between the two still finds its place.
 * A step planned again tells it again; the machine answers one it holds
 * at once.
 *
 * A step that renews a team — its writer changed the team's shape at the
 * arrangement's state `rev` — prepares the frames of the draft's deck laid
 * on that state or a newer one, the team's older frames stale from then on
 * (stageFrames): even when its plan changes nothing, so the frame of the new
 * shape is in before the step is answered, and before any deck it writes.
 *
 * What a writer must note as the deck changes — that a change is its own —
 * it notes in the same synchronous run, right before the deck it makes is
 * heard: never for a plan dropped, planned again, or one that changed
 * nothing.
 *
 * A door's fault — the frames', or no answer to an arrival — writes
 * nothing: the deck and its frames stay as they were, and the queue goes
 * on. Neither does a step once the runtime is gone: it answers gone — at
 * once, even while an answer is still owed by a door or a gate that will
 * never give it now.
 */
import type { DeckAction, DeckState, WorkspaceView } from "../domain/deck";
import type { FrameFault } from "../ipc/arrangement";
import type { ArrangementFeed, ForkArrival } from "./arrangementFeed";
import { draftActions, type AllDeckActions } from "./deckActions";
import { createDeckStore, type DeckStore } from "./deckStore";
import type { Renew, StageFrames } from "./stageFrames";

/** What a write is planned on: every transition of the deck, over a draft,
 * the draft's deck as it stands, and the forks the write seats. */
export type DeckDraft = AllDeckActions & {
  getSnapshot(): DeckState;
  /** The write seats a fork right after its source: the arrangement is told
   * before the deck is written. */
  arrive(arrival: ForkArrival): void;
  /** Do `act` the moment the write lands, before the deck it makes is
   * heard; never, when it does not. */
  landing(act: () => void): void;
};

/** How a write ended: written — `changed` when the plan changed the deck, at
 * the revision the deck stands at after it — or not written, for a door's
 * fault, or because the runtime went first. */
export type Written<T> =
  | { kind: "written"; value: T; changed: boolean; revision: number }
  | { kind: "failed"; fault: FrameFault }
  | { kind: "gone" };

interface StageLocation {
  readonly workspaceId: string;
  readonly team: string | undefined;
}

export interface DeckWrites {
  /** The current visit to a workspace's cards or team. A return to the
   * same place is a new visit. */
  location(): StageLocation;
  /** The workspace view as it stands when a write is acknowledged. */
  viewOf(workspaceId: string): WorkspaceView | undefined;
  /** Plan a write on a draft of the deck, and write it once every step
   * before it is done, the forks it seats are answered by the arrangement,
   * and the frames of the deck it makes are in — with `renew`, those of the
   * renewed team laid on its `rev` or a newer state, even when the plan
   * changes nothing. The plan
   * is synchronous, reads and writes only the draft — and `basis`, the one
   * fact it reads besides — and may be run more than once; what it returns
   * is answered with the write. A plan that throws answers its own caller,
   * and the queue goes on. A plan whose deck or basis moved while its
   * frames were on the way is planned again — with a moved basis, whatever
   * the frames it no longer needs answered. */
  write<T>(plan: (draft: DeckDraft) => T, renew?: Renew, basis?: () => boolean): Promise<Written<T>>;
  /** The runtime is going: a step still waiting for its frames writes
   * nothing, and no step runs after — each answers gone. */
  dispose(): void;
}

/** A step that outlived the runtime: it wrote nothing. */
const GONE = { kind: "gone" } as const;

/** A draft over `store`'s deck as it stands, the transitions that changed
 * it, in order, the forks' arrivals it told of, in order, and what it does
 * as it lands. */
function draftOf(store: DeckStore): { draft: DeckDraft; kept: DeckAction[]; arrivals: ForkArrival[]; landings: (() => void)[] } {
  const deck = createDeckStore(store.getSnapshot(), store.titleAgents);
  const kept: DeckAction[] = [];
  const keeping: DeckStore = {
    ...deck,
    dispatch(action) {
      const before = deck.revision();
      const after = deck.dispatch(action);
      if (deck.revision() !== before) kept.push(action);
      return after;
    },
  };
  const arrivals: ForkArrival[] = [];
  const arrive = (arrival: ForkArrival) => {
    arrivals.push(arrival);
  };
  const landings: (() => void)[] = [];
  const landing = (act: () => void) => {
    landings.push(act);
  };
  return { draft: { ...draftActions(keeping), getSnapshot: deck.getSnapshot, arrive, landing }, kept, arrivals, landings };
}

export function createDeckWrites(
  store: DeckStore,
  frames: Pick<StageFrames, "prepare">,
  /** Where a fork's arrival is told, and answered. */
  feed: Pick<ArrangementFeed, "arrived">,
): DeckWrites {
  let location: StageLocation;
  function trackLocation() {
    const { activeId, viewByWs } = store.getSnapshot();
    const team = viewByWs[activeId]?.teamOpen;
    if (location?.workspaceId !== activeId || location.team !== team) location = { workspaceId: activeId, team };
  }
  trackLocation();
  const stopTracking = store.subscribe(trackLocation);
  let disposed = false;
  let leave: () => void = () => {};
  /** Settles to gone once the runtime goes: a step waiting for its frames
   * waits for this too. */
  const gone = new Promise<typeof GONE>((resolve) => {
    leave = () => resolve(GONE);
  });
  let tail: Promise<unknown> = Promise.resolve();

  async function step<T>(plan: (draft: DeckDraft) => T, renew: Renew | undefined, basis: (() => boolean) | undefined): Promise<Written<T>> {
    for (;;) {
      if (disposed) return GONE;
      const before = store.revision();
      const read = basis?.();
      const { draft, kept, arrivals, landings } = draftOf(store);
      const value = plan(draft);
      if (kept.length === 0 && renew === undefined) return { kind: "written", value, changed: false, revision: before };
      for (const arrival of arrivals) {
        const told = await Promise.race([feed.arrived(arrival), gone]);
        if (disposed || told.kind === "gone") return GONE;
        if (told.kind === "fault") return { kind: "failed", fault: told.fault };
      }
      const prepared = await Promise.race([frames.prepare(draft.getSnapshot(), renew), gone]);
      if (disposed || prepared.kind === "gone") return GONE;
      if (basis?.() !== read) continue;
      if (prepared.kind === "failed") return { kind: "failed", fault: prepared.fault };
      if (store.revision() !== before) continue;
      if (kept.length === 0) return { kind: "written", value, changed: false, revision: before };
      for (const act of landings) act();
      store.dispatchAll(kept);
      return { kind: "written", value, changed: true, revision: store.revision() };
    }
  }

  return {
    location: () => location,
    viewOf: (workspaceId) => store.getSnapshot().viewByWs[workspaceId],
    write(plan, renew, basis) {
      const run = tail.then(() => step(plan, renew, basis));
      tail = run.catch(() => undefined);
      return run;
    },
    dispose() {
      stopTracking();
      disposed = true;
      leave();
    },
  };
}
