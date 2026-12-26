/**
 * How many rows a windowed list keeps mounted beyond its visible edges.
 *
 * The browser scrolls on a thread of its own and rows are mounted on the
 * page's: whatever a scroll covers while the page is busy must be mounted
 * already, or it is seen blank. So the number follows the speed — a few rows
 * at rest and in a slow scroll, more in a fling.
 */

/** Kept at rest and in a slow scroll. */
export const SPARE_ROWS = 6;
/** Kept in the fastest: each costs a mount, and a list of heavy rows would
 * pay for more with the very delay they are there to cover. */
const MOST_SPARE_ROWS = 20;
/** How long the page may be busy without a blank showing. */
const BUSY_MS = 40;
/** A pause this long between two steps is a new scroll. */
const PAUSE_MS = 150;

/** The spare rows for a scroll of `speed` rows a millisecond. */
export function spareRowsAt(speed: number): number {
  return Math.min(MOST_SPARE_ROWS, Math.max(SPARE_ROWS, Math.ceil(speed * BUSY_MS)));
}

/** A scroll in progress: where it was last heard of and when, and the spare
 * rows it has asked for. */
export interface ScrollRun {
  top: number;
  at: number;
  spare: number;
}

/** The run once the list was heard at `top`. The number only grows while the
 * run lasts: following every change of speed would mount and drop the same
 * rows over and over. A first step says nothing of speed — a jump, by a key
 * or a click on the scrollbar, is one. */
export function scrolledTo(run: ScrollRun | null, top: number, at: number, rowHeight: number): ScrollRun {
  if (run === null || at - run.at > PAUSE_MS) return { top, at, spare: SPARE_ROWS };
  const passed = at - run.at;
  if (passed <= 0 || rowHeight <= 0) return run;
  const speed = Math.abs(top - run.top) / rowHeight / passed;
  return { top, at, spare: Math.max(run.spare, spareRowsAt(speed)) };
}

/** The run once the list moved ITSELF to `top` — a reveal, a row held in its
 * place, a fold: nobody scrolled that far, so the next step counts from
 * there. */
export function movedItselfTo(run: ScrollRun | null, top: number): ScrollRun | null {
  return run && { ...run, top };
}
