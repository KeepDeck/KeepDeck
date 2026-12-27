/**
 * The stage as the page last measured it.
 *
 * Each frame records the stage area and the settled window reported by
 * the window phase. Listeners waiting for a tile's first size hear only
 * changes to that measure.
 */
import type { StageMeasure } from "../ipc/generated/arrangement/StageMeasure";

export interface StageMeasures {
  /** The measure held; none before the first. */
  current(): StageMeasure | null;
  /** Hold `measure`: told to the listeners unless it is the one held. */
  set(measure: StageMeasure): void;
  /** Be told each time another measure is held. */
  subscribe(listener: () => void): () => void;
}

/** Whether `a` and `b` are the same measure: the same area and window. */
function same(a: StageMeasure, b: StageMeasure): boolean {
  return a.area.width === b.area.width && a.area.height === b.area.height && a.n === b.n;
}

export function createStageMeasure(): StageMeasures {
  let current: StageMeasure | null = null;
  const listeners = new Set<() => void>();
  return {
    current: () => current,
    set(measure) {
      if (current !== null && same(current, measure)) return;
      current = measure;
      for (const listener of [...listeners]) listener();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
