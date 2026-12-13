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
 * The door's fault writes nothing: the deck and its frames stay as they
 * were, and the queue goes on. Neither does a step once the runtime is
 * gone: it answers gone — at once, even while its frames are still owed by
 * a door or a gate that will never answer now.
 */
import type { DeckAction, DeckState } from "../domain/deck";
import type { FrameFault } from "../ipc/arrangement";
import { draftActions, type AllDeckActions } from "./deckActions";
import { createDeckStore, type DeckStore } from "./deckStore";
import type { StageFrames } from "./stageFrames";

/** What a write is planned on: every transition of the deck, over a draft,
 * and the draft's deck as it stands. */
export type DeckDraft = AllDeckActions & { getSnapshot(): DeckState };

/** How a write ended: written — `changed` when the plan changed the deck, at
 * the revision the deck stands at after it — or not written, for the door's
 * fault, or because the runtime went first. */
export type Written<T> =
  | { kind: "written"; value: T; changed: boolean; revision: number }
  | { kind: "failed"; fault: FrameFault }
  | { kind: "gone" };

export interface DeckWrites {
  /** Plan a write on a draft of the deck, and write it once every step
   * before it is done and the frames of the deck it makes are in. The plan
   * is synchronous, reads and writes only the draft, and may be run more
   * than once; what it returns is answered with the write. A plan that
   * throws answers its own caller, and the queue goes on. */
  write<T>(plan: (draft: DeckDraft) => T): Promise<Written<T>>;
  /** The runtime is going: a step still waiting for its frames writes
   * nothing, and no step runs after — each answers gone. */
  dispose(): void;
}

/** A step that outlived the runtime: it wrote nothing. */
const GONE = { kind: "gone" } as const;

/** A draft over `store`'s deck as it stands, and the transitions that
 * changed it, in order. */
function draftOf(store: DeckStore): { draft: DeckDraft; kept: DeckAction[] } {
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
  return { draft: { ...draftActions(keeping), getSnapshot: deck.getSnapshot }, kept };
}

export function createDeckWrites(store: DeckStore, frames: Pick<StageFrames, "prepare">): DeckWrites {
  let disposed = false;
  let leave: () => void = () => {};
  /** Settles to gone once the runtime goes: a step waiting for its frames
   * waits for this too. */
  const gone = new Promise<typeof GONE>((resolve) => {
    leave = () => resolve(GONE);
  });
  let tail: Promise<unknown> = Promise.resolve();

  async function step<T>(plan: (draft: DeckDraft) => T): Promise<Written<T>> {
    for (;;) {
      if (disposed) return GONE;
      const before = store.revision();
      const { draft, kept } = draftOf(store);
      const value = plan(draft);
      if (kept.length === 0) return { kind: "written", value, changed: false, revision: before };
      const prepared = await Promise.race([frames.prepare(draft.getSnapshot()), gone]);
      if (disposed || prepared.kind === "gone") return GONE;
      if (prepared.kind === "failed") return { kind: "failed", fault: prepared.fault };
      if (store.revision() !== before) continue;
      store.dispatchAll(kept);
      return { kind: "written", value, changed: true, revision: store.revision() };
    }
  }

  return {
    write(plan) {
      const run = tail.then(() => step(plan));
      tail = run.catch(() => undefined);
      return run;
    },
    dispose() {
      disposed = true;
      leave();
    },
  };
}
