import type { ArrangementFeed } from "./arrangementFeed";
import type { DeckStore } from "./deckStore";
import { createDeckWrites, type DeckWrites } from "./deckWrites";
import { createStageFrames, type StageFrames } from "./stageFrames";
import { frameDoor, type FrameDoor } from "./stageFrames.test-support";

/** The feed's gate, open: the machine took this page's chrome. */
const TAKEN: Pick<ArrangementFeed, "taken" | "subscribe"> = {
  taken: () => Promise.resolve(),
  subscribe: () => () => {},
};

/** The deck's one queue of writes, as a test of a writer of the deck holds
 * it. */
export interface DeckQueue {
  writes: DeckWrites;
  frames: StageFrames;
  /** The frame door the frames ask. */
  door: FrameDoor;
  /** The revisions the deck changed to with a frame of it not in — noted by
   * a listener of the store's, on every change. Empty while every write
   * waited for the frames of the deck it made. */
  unframed: readonly number[];
  /** The queue and the frames go, as the runtime's do. */
  dispose(): void;
}

/**
 * The deck's one queue of writes over `store` — the real queue over the real
 * frames, asked through `door` — for a test of a writer of the deck. The
 * frames are started as the runtime starts them, the machine having taken
 * this page's chrome.
 */
export function deckQueue(store: DeckStore, door: FrameDoor = frameDoor()): DeckQueue {
  const frames = createStageFrames({ deck: store, door: door.door, feed: TAKEN });
  frames.start();
  const writes = createDeckWrites(store, frames);
  const unframed: number[] = [];
  const stop = store.subscribe(() => {
    if (!frames.filled()) unframed.push(store.revision());
  });
  return {
    writes,
    frames,
    door,
    unframed,
    dispose() {
      stop();
      writes.dispose();
      frames.dispose();
    },
  };
}
