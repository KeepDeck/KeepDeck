import type { ArrangementFeed, ArrivedAnswer, ForkArrival } from "./arrangementFeed";
import type { DeckStore } from "./deckStore";
import { createDeckWrites, type DeckWrites } from "./deckWrites";
import { createStageFrames, type StageFrames } from "./stageFrames";
import { frameDoor, type FrameDoor } from "./stageFrames.test-support";

/** The feed's gate, open: the machine took this page's deck. */
const TAKEN: Pick<ArrangementFeed, "taken" | "subscribe"> = {
  taken: () => Promise.resolve(),
  subscribe: () => () => {},
};

/** The arrangement's answer to an arrival it wrote. */
const SAVED: ArrivedAnswer = { kind: "answered", arrival: { kind: "saved" } };

/** Where the queue tells a fork's arrival, as a test of a writer of the deck
 * holds it. */
export interface ArrivalFeed {
  /** The feed, as the arrangement's is one to the queue. */
  readonly feed: Pick<ArrangementFeed, "arrived">;
  /** The arrivals told, in the order told. */
  readonly told: readonly ForkArrival[];
  /** Hold the answers from now on, until `release`. */
  hold(): void;
  /** Give the held answers, in the order told, and hold no more. */
  release(): void;
  /** Answer the next arrival with `answer`, once. */
  answer(answer: ArrivedAnswer): void;
}

/**
 * The arrangement's feed of arrivals for a test of a writer of the deck: it
 * answers each arrival as saved, or as `answer` set it, at once; `hold`
 * delays only the answer's arrival, as a write to disk would.
 */
export function arrivalFeed(): ArrivalFeed {
  const told: ForkArrival[] = [];
  let held: (() => void)[] | null = null;
  let next: ArrivedAnswer | null = null;
  return {
    feed: {
      arrived(arrival) {
        told.push(arrival);
        const answer = next ?? SAVED;
        next = null;
        if (held === null) return Promise.resolve(answer);
        const queue = held;
        return new Promise((resolve) => queue.push(() => resolve(answer)));
      },
    },
    told,
    hold() {
      held ??= [];
    },
    release() {
      const queue = held ?? [];
      held = null;
      for (const give of queue) give();
    },
    answer(answer) {
      next = answer;
    },
  };
}

/** The deck's one queue of writes, as a test of a writer of the deck holds
 * it. */
export interface DeckQueue {
  writes: DeckWrites;
  frames: StageFrames;
  /** The frame door the frames ask. */
  door: FrameDoor;
  /** Where the queue tells the forks a write seats. */
  arrivals: ArrivalFeed;
  /** The revisions the deck changed to with a frame of it not in — noted by
   * a listener of the store's, on every change. Empty while every write
   * waited for the frames of the deck it made. */
  unframed: readonly number[];
  /** The queue and the frames go, as the runtime's do. */
  dispose(): void;
}

/**
 * The deck's one queue of writes over `store` — the real queue over the real
 * frames, asked through `door`, telling forks' arrivals to a test feed — for
 * a test of a writer of the deck. The frames are started as the runtime
 * starts them, the machine having taken this page's deck.
 */
export function deckQueue(store: DeckStore, door: FrameDoor = frameDoor()): DeckQueue {
  const frames = createStageFrames({ deck: store, door: door.door, feed: TAKEN });
  frames.start();
  const arrivals = arrivalFeed();
  const writes = createDeckWrites(store, frames, arrivals.feed);
  const unframed: number[] = [];
  const stop = store.subscribe(() => {
    if (!frames.filled()) unframed.push(store.revision());
  });
  return {
    writes,
    frames,
    door,
    arrivals,
    unframed,
    dispose() {
      stop();
      writes.dispose();
      frames.dispose();
    },
  };
}
