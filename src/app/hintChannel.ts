/**
 * The page's one hint over the deck, as it holds it: the hint shown now and
 * the timer that takes it down — or the person's input reaching an agent,
 * or the hint's own button, before its time. What a hint is, what it says,
 * what input takes it down and how long it stays are presentation's
 * (presentation/hints.ts); HintHost draws it. The runtime holds the one
 * channel; whoever has something to hint at shows it here, and the
 * terminals' surface tells it of the input it hands an agent.
 */
import { HINT_SHOWN_MS, takenDownBy, takenDownByShape, type Hint, type PersonInput, type ShapeHint } from "../presentation/hints";

export interface HintChannel {
  /** Show `hint` now, in place of the one shown, for HINT_SHOWN_MS from now. */
  show(hint: Hint): void;
  /** The hint shown now — the same object until it changes; null with none. */
  current(): Hint | null;
  /** The person's `input` reached an agent: the hint shown down now, when
   * that input takes it down (`takenDownBy`). */
  heard(input: PersonInput): void;
  /** Take `hint` down now — only while it is the one shown. */
  dismiss(hint: Hint): void;
  /** An item of a team's shape ended as `end` says (`hintOfShape`): its
   * hint shown, as `show` shows one — or the hint shown taken down now,
   * when the end takes it down (`takenDownByShape`). */
  shaped(end: ShapeHint): void;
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

  /** `hint` shown in place of the one shown, for HINT_SHOWN_MS from now. */
  const show = (hint: Hint) => {
    if (disposed) return;
    stopTimer();
    shown = hint;
    timer = setTimeout(takeDown, HINT_SHOWN_MS);
    notify();
  };

  return {
    show,
    current: () => shown,
    heard(input) {
      if (shown !== null && takenDownBy(shown, input)) takeDown();
    },
    dismiss(hint) {
      if (shown === hint) takeDown();
    },
    shaped(end) {
      switch (end.kind) {
        case "show":
          show(end.hint);
          return;
        case "plaqueDown":
          if (shown !== null && takenDownByShape(shown, end)) takeDown();
          return;
      }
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
