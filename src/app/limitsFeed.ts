import { errorMessage } from "@keepdeck/plugin-api";
import type { LimitsStanding } from "../ipc/generated/limits/LimitsStanding";
import type { LimitsTold } from "../ipc/generated/limits/LimitsTold";
import { log } from "../ipc/log";

/** What the page is asked for: to read an agent's limits, or to tell the
 * user of one about to run out. */
export type LimitsAsk = Exclude<LimitsTold, { kind: "standing" }>;

/** The page's end of the limits' channel. */
export interface LimitsFeed {
  /** Hear the limits from now on; resolves once they are heard, and never
   * again anew: once per page life. */
  start(): Promise<void>;
  /** How every limit stands; null as long as that is not known. */
  getSnapshot(): LimitsStanding | null;
  subscribe(listener: () => void): () => void;
  /** What the page is asked for from now on. */
  onAsk(listener: (ask: LimitsAsk) => void): () => void;
}

/** The page's copy of how the limits stand, kept as the core tells it, and
 * the way of what it asks for to whoever does it. Nothing is decided here. */
export function createLimitsFeed(hear: (onTold: (told: LimitsTold) => void) => Promise<void>): LimitsFeed {
  let standing: LimitsStanding | null = null;
  let heard: Promise<void> | null = null;
  const listeners = new Set<() => void>();
  const askListeners = new Set<(ask: LimitsAsk) => void>();

  const told = (word: LimitsTold): void => {
    if (word.kind !== "standing") {
      for (const listener of [...askListeners]) listener(word);
      return;
    }
    standing = word.standing;
    for (const listener of [...listeners]) listener();
  };

  return {
    start() {
      heard ??= hear(told).catch((error: unknown) => {
        log.error("web:limits", `the limits cannot be heard: ${errorMessage(error)}`);
      });
      return heard;
    },
    getSnapshot: () => standing,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    onAsk(listener) {
      askListeners.add(listener);
      return () => askListeners.delete(listener);
    },
  };
}
