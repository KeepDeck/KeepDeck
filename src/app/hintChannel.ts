/**
 * The page's one hint over the deck, as it holds it: the hint shown now and
 * the timer that takes it down — or the hint's own button, before its time.
 * What a hint is, what it says and how long it stays are presentation's
 * (presentation/hints.ts); HintHost draws it. The runtime holds the one
 * channel; whoever has something to hint at shows it here.
 */
import { HINT_SHOWN_MS, type Hint } from "../presentation/hints";

export interface HintChannel {
  /** Show `hint` now, in place of the one shown, for HINT_SHOWN_MS from now. */
  show(hint: Hint): void;
  /** The hint shown now — the same object until it changes; null with none. */
  current(): Hint | null;
  /** Take `hint` down now — only while it is the one shown. */
  dismiss(hint: Hint): void;
  /** Be told of each change of the hint shown. */
  subscribe(listener: () => void): () => void;
  dispose(): void;
}

export function createHintChannel(): HintChannel {
  let shown: Hint | null = null;
  /** The timer that takes the hint shown down; null with none shown. */
  let timer: ReturnType<typeof setTimeout> | null = null;
  const listeners = new Set<() => void>();
  let disposed = false;

  const notify = () => {
    for (const listener of [...listeners]) listener();
  };

  const stopTimer = () => {
    if (timer === null) return;
    clearTimeout(timer);
    timer = null;
  };

  /** The hint shown down, its timer with it, telling the listeners. */
  const takeDown = () => {
    stopTimer();
    shown = null;
    notify();
  };

  return {
    show(hint) {
      if (disposed) return;
      stopTimer();
      shown = hint;
      timer = setTimeout(takeDown, HINT_SHOWN_MS);
      notify();
    },
    current: () => shown,
    dismiss(hint) {
      if (shown === hint) takeDown();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    dispose() {
      disposed = true;
      stopTimer();
      shown = null;
      listeners.clear();
    },
  };
}
