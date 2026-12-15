/**
 * The stage as the page last measured it.
 *
 * The terminal surface measures the stage in every frame it lays out: its
 * area, the settled window the shell stood in the view of — by the window
 * phase's own fact, never by comparing the viewport — and whether the docked
 * panel's column stood beside it. This owner holds the last of them, for
 * whoever asks a tile's first size of it, and tells its listeners each time
 * it changes: a measure equal to the one held changes nothing.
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

/** Whether `a` and `b` are the same measure: the same area, window and column. */
function same(a: StageMeasure, b: StageMeasure): boolean {
  return a.area.width === b.area.width && a.area.height === b.area.height && a.n === b.n && a.dock === b.dock;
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
