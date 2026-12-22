/**
 * The anchor's CHOICE, PURE on purpose — the half of the correction
 * the library does not own.
 *
 * The library corrects SIZE changes above the viewport by itself;
 * INSERTIONS above are our half, and the choosing of the anchor is a
 * decision, not a side effect: the anchor is the row that is READ, BY
 * KEY: the first that starts in view, or the one that fills the view when
 * none does — never an overscan row outside it, which rows landing between
 * it and the view leave where it was. A landed WORKSPACE page above a watched
 * other-row shifts the row's INDEX by the page size while its KEY
 * stays — anchoring by index would hold a DIFFERENT row, the exact
 * jump this corrects.
 *
 * The COMPENSATION's inputs are the live effect's: it resolves the
 * anchor's index in the FULL queue and asks the library's measured
 * positions for its start. Where the list goes from them is
 * `anchoredScroll`.
 *
 * VANISHED KEY — the explicit, named branch in the live effect: when
 * the anchor's key leaves the queue (a real composition change:
 * search, scope, invalidation), the answer is HOLD THE CURRENT
 * OFFSET — whatever now occupies the viewport stays where it is, and
 * the anchor moves at once to whatever is now first visible. A
 * jump to the top would decide for the user in the one moment we
 * ourselves do not know what happened. NOT-YET-MEASURED keys take
 * the same branch: an unmeasured key is the map's youth, not the
 * row's death — treating it as vanished would restore the jump.
 *
 * Extracted PURE so the stand can verify the CHOICE directly —
 * happy-dom computes no geometry, and the DOM half (applying the
 * offset) is the browser's, witnessed by the user, not by this suite.
 */

/** One virtual row as the anchor choice sees it. */
export interface AnchorRow {
  key: string;
  start: number;
  end: number;
}

/** What of the list is in view: from where, and how much. */
export interface View {
  top: number;
  height: number;
}

/** The held row as last seen: where it started, and where the list stood. */
export interface AnchorState {
  key: string;
  start: number;
  /** The scroll box's own offset, read off the element. */
  scrollTop: number;
  /** The offset the virtualizer held at that moment. It learns of a scroll
   * from the scroll's event and moves this itself when it corrects a row's
   * size, so what it gained since is the corrections. */
  heard: number;
}

/**
 * Where the list goes so the anchor row stays where the person has it, now
 * that it starts at `start`: along with the row, from where the list stands
 * NOW — less what the virtualizer already moved it by for rows it measured
 * since. A row that did not move leaves the scroll exactly as it is.
 *
 * From now, never from the scroll as last seen: WebKit scrolls off the main
 * thread, so between a scroll and its event the box is already further than
 * anything here has heard. Placed by the old reading, every fresh array of
 * unchanged rows threw a running scroll back by that distance.
 *
 * The one move that is nobody's scroll is the browser's own, pulling a list
 * that got shorter up to its new `end`: the row is then placed from where
 * the list stood before it.
 */
export function anchoredScroll(
  anchor: AnchorState,
  now: { start: number; scrollTop: number; heard: number; end: number },
): number {
  const moved = now.start - anchor.start;
  const corrected = now.heard - anchor.heard;
  const pulledUp = now.scrollTop >= now.end && now.scrollTop < anchor.scrollTop + corrected;
  return pulledUp ? anchor.scrollTop + moved : now.scrollTop + moved - corrected;
}

const starts = ({ start }: Pick<AnchorRow, "start">, { top, height }: View) => start >= top && start < top + height;
const covers = ({ start, end }: Pick<AnchorRow, "start" | "end">, { top }: View) => start <= top && end > top;

/** Some of the row is in view. */
export function inView(row: Pick<AnchorRow, "start" | "end">, view: View): boolean {
  return starts(row, view) || covers(row, view);
}

/** The first row whose top is in view; with none, the one that stands over
 * all of it, as a long text does. `rows` may arrive in any order; those
 * outside the view are never the anchor. */
export function pickAnchor(rows: readonly AnchorRow[], view: View): AnchorRow | undefined {
  const sorted = [...rows].sort((a, b) => a.start - b.start);
  return sorted.find((row) => starts(row, view)) ?? sorted.find((row) => covers(row, view));
}

/**
 * Where the virtualizer's own correction for a measured row goes: `by` from
 * where the list stands now. Its own answer counts from the last scroll it
 * heard of, and throws a scroll that has run on since back by the
 * difference. At the list's end the box may stand short of what was asked of
 * it, its content not grown yet — there what was heard is the truer place.
 */
export function correctedScroll(by: number, now: { scrollTop: number; heard: number; end: number }): number {
  return (now.scrollTop >= now.end && now.scrollTop < now.heard ? now.heard : now.scrollTop) + by;
}

/** Where the list stands once a person's own change held `start` — the
 * row it happened at (`changedAfter`): the scroll stays when that row is
 * in view or below, and comes up to it when it was scrolled past, so what
 * the change opens is below it, in sight. */
export function heldScroll(scrollTop: number, start: number): number {
  return Math.min(scrollTop, start);
}

/** Where a change of the rows happened, as the item it happened AFTER: the
 * key standing just before the first place the two orders part — a
 * heading whose group opened or shut under it. Null when they part at the
 * very top, or not at all. What a person's own change (a fold) holds in
 * place, instead of the first row in view: the rows it opened go below
 * the heading clicked, never above the viewport where nobody sees them. */
export function changedAfter(before: readonly string[], after: readonly string[]): string | null {
  const length = Math.min(before.length, after.length);
  let at = 0;
  while (at < length && before[at] === after[at]) at++;
  if (at === before.length && at === after.length) return null;
  return at > 0 ? after[at - 1] : null;
}
