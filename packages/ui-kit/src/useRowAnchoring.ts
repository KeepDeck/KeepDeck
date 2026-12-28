import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import type { RefObject } from "react";
import type {
  ReactVirtualizer,
  VirtualItem,
} from "@tanstack/react-virtual";
import { anchorThatStayed, anchoredScroll, heldScroll, inView, leftPlace, pickAnchor, type AnchorRow, type AnchorState, type View } from "./rowAnchor";

interface UseRowAnchoringInput<Row> {
  /** The SCROLL container — a list element in one caller, the panel
   * around it in another. Only its scroll offset is read. */
  listRef: RefObject<HTMLElement | null>;
  /** The full list, stable by identity between renders — the effect
   * below acts on a CHANGE of this array and on nothing else. */
  queue: readonly Row[];
  /** A row's identity. Stable, and never an index: the whole point is
   * to survive a list whose composition moved. */
  keyOf: (row: Row) => string;
  virtualItems: readonly VirtualItem[];
  lastVirtualIndex: number;
  rowVirtualizer: Pick<
    ReactVirtualizer<HTMLElement, HTMLElement>,
    "measurementsCache" | "getTotalSize" | "scrollOffset"
  >;
  /** The row a change of THIS queue was the person's own act at (the
   * heading of a group they folded), or null. Held instead of the first
   * row in view: the rows the act opens go below it, and a row scrolled
   * up under the top edge comes down to it — never an act whose result
   * lands above the viewport, out of sight. */
  holdKey?: string | null;
  /** A fold in flight that walks the scroll over time: the hold hands it
   * the walk instead of jumping (true: it took it). */
  holdWalk?: (from: number, to: number) => boolean;
  /** Told how far a compensation moved the scroll — a fold in flight
   * moves its walk with it. */
  onShift?: (by: number) => void;
  /** Told after each write of the scroll here (`RowWindow.movedItself`). */
  movedItself: () => void;
}

/** Keep the row being read at its viewport offset when the list grows
 * above it. The anchor is keyed by row identity, not by a virtual index
 * that an insertion can shift.
 *
 * Shared by every windowed list in the app: what moves rows in above the
 * one being read differs per list — a landed page here, an agent's
 * publish there — but the correction does not, and a second copy of it
 * would be a second place for the two-effects rule below to be got
 * wrong.
 *
 * What this does NOT own: a row that keeps its key and changes HEIGHT (a
 * title edited to wrap a second line). No queue change, so nothing here
 * runs — the virtualizer's own re-measure answers it when the
 * ResizeObserver reports, after the layout phase: a row ENTIRELY above
 * the fold shifts the scroll by its growth (tanstack's default
 * shouldAdjustScrollPositionOnItemSizeChange), so the row being read
 * stays; a row spanning the fold grows below the reading line, and what
 * is under it moves down — honestly, the content grew there. */
/**
 * CONTRACT: the scroll element is mounted with the hook and stays the
 * same element for the hook's life — its scroll listener is attached once,
 * at mount. A consumer that renders its scroll box only after loading
 * (an early `return` before the list) would leave the listener unattached
 * and the anchor stale: mount the box, and put the loading state inside.
 */
export function useRowAnchoring<Row>({
  listRef,
  queue,
  keyOf,
  virtualItems,
  lastVirtualIndex,
  rowVirtualizer,
  holdKey = null,
  holdWalk,
  onShift,
  movedItself,
}: UseRowAnchoringInput<Row>): (key: string) => void {
  // The insertion-above correction — TWO SEPARATE EFFECTS, never one:
  // ARMING remembers the row being read (`pickAnchor`) and its offset (it
  // runs on RANGE changes — ordinary scrolling re-arms, that is the
  // point); COMPENSATION shifts the scroll and runs ONLY on QUEUE
  // changes (a landed page). The merged version armed rarely but
  // compensated on every range change — an ordinary scroll to row 50
  // found the stale anchor at index 0 and flung the list back to the
  // top: the regression the review caught live.
  // The lookup runs over the FULL QUEUE, never the window: the target
  // case is a watched other-row near the viewport's top, twenty
  // workspace rows landing ABOVE it — after the insertion it sits
  // ~twenty heights further down and OUTSIDE the new window. A
  // window-only lookup would misread the SAME key as vanished and
  // hand the anchor to an inserted row — the very jump this exists to
  // prevent. The position comes from the library's measured cache
  // (`startOf`) — every row, window or no window; our own
  // queue array supplies the key's index. The vanished/not-yet-
  // measured branch holds the offset and re-arms.
  const anchorRef = useRef<AnchorState | null>(null);
  // Where the anchor's key stood in the queue when last found — checked
  // first, so the lookup on every scroll event is one comparison, and a
  // scan only when the queue really moved (a files tree runs to tens of
  // thousands of rows, at sixty-plus scroll events a second).
  const anchorIndex = useRef(-1);
  const indexOfAnchor = (rows: readonly Row[], keyOfRow: (row: Row) => string, key: string) => {
    const hint = anchorIndex.current;
    const index =
      hint >= 0 && hint < rows.length && keyOfRow(rows[hint]) === key
        ? hint
        : rows.findIndex((row) => keyOfRow(row) === key);
    anchorIndex.current = index;
    return index;
  };
  // A row's MEASURED start — never the library's getOffsetForIndex, which
  // is the scroll offset that would ALIGN the row, clamped to the furthest
  // the list can scroll: for a row starting past that (any first visible
  // row within a row of the end) it is not the row's start, and an anchor
  // held from it pushed the scroll forward when a page landed below.
  // getTotalSize first: it rebuilds the positions from every height
  // measured so far — rows that mounted in this very commit included.
  const startOf = (index: number): number | null => {
    rowVirtualizer.getTotalSize();
    return rowVirtualizer.measurementsCache[index]?.start ?? null;
  };
  const windowRowsOf = () =>
    virtualItems.map((v) => ({ key: String(v.key), index: v.index, start: v.start, end: v.end }));
  const viewOf = (list: HTMLElement): View => ({ top: list.scrollTop, height: list.clientHeight });
  const heardOf = (list: HTMLElement) => rowVirtualizer.scrollOffset ?? list.scrollTop;
  /** Hold this row, as it stands now. */
  const arm = (list: HTMLElement, key: string, start: number, index: number) => {
    anchorIndex.current = index;
    anchorRef.current = { key, start, scrollTop: list.scrollTop, heard: heardOf(list) };
  };
  // The full re-pick: the row read in this render's window.
  const armFirstVisible = (list: HTMLElement) => {
    const first = pickAnchor(windowRowsOf(), viewOf(list));
    if (first) arm(list, first.key, first.start, first.index);
    else anchorRef.current = null;
  };
  // COMPENSATION FIRST, arming second — declaration order is the run
  // order of layout effects: when a landed page changes BOTH the
  // queue and the range in one commit, compensation must read the
  // PREVIOUS scroll's anchor before arming overwrites it with the
  // new window's first row.
  //
  // COMPENSATION — on queue changes ONLY: if rows landed above the
  // armed anchor, shift the scroll so the anchor key keeps its
  // offset. useLayoutEffect: the shift must land in the layout phase,
  // before the browser paints — a passive effect would flash the
  // un-shifted position first.
  // The values every effect below reads, kept current each render. The
  // dependency arrays are the TRIGGERS (a queue change, a scroll/range
  // change, mount), not a list of values: re-running compensation on every
  // scroll or arming on every measured row would be the stale-anchor
  // regression the comments above record. Each effect therefore reads the
  // latest render through this ref.
  const latest = useRef({
    listRef,
    keyOf,
    holdKey,
    holdWalk,
    onShift,
    movedItself,
    rowVirtualizer,
    startOf,
    windowRowsOf,
    viewOf,
    heardOf,
    arm,
    armFirstVisible,
    indexOfAnchor,
  });
  latest.current = {
    listRef,
    keyOf,
    holdKey,
    holdWalk,
    onShift,
    movedItself,
    rowVirtualizer,
    startOf,
    windowRowsOf,
    viewOf,
    heardOf,
    arm,
    armFirstVisible,
    indexOfAnchor,
  };
  const queueRef = useRef(queue);
  // The rows as the last commit drew them: where each stood before this one.
  const drawnRef = useRef<readonly AnchorRow[]>([]);
  useLayoutEffect(() => {
    const {
      listRef,
      keyOf,
      holdKey,
      holdWalk,
      onShift,
      movedItself,
      startOf,
      heardOf,
      arm,
      armFirstVisible,
      indexOfAnchor,
    } = latest.current;
    const list = listRef.current;
    if (!list) return;
    const prevQueue = queueRef.current;
    queueRef.current = queue;
    if (prevQueue === queue) return; // not a queue change — never act
    const scrollTop = list.scrollTop;
    // The person's own act holds the row it happened at: where it stands
    // when in view or below, at the top edge when it was scrolled up past
    // it. Rows above it did not move, so its start is the same as before.
    const heldIndex = holdKey === null ? -1 : indexOfAnchor(queue, keyOf, holdKey);
    const heldStart = heldIndex >= 0 ? startOf(heldIndex) : null;
    if (holdKey !== null && heldStart !== null) {
      const held = heldScroll(scrollTop, heldStart);
      if (held !== scrollTop && !holdWalk?.(scrollTop, held)) {
        list.scrollTop = held;
        movedItself();
        queueMicrotask(() => list.dispatchEvent(new Event("scroll")));
      }
      arm(list, holdKey, heldStart, heldIndex);
      return;
    }
    const seen = anchorRef.current;
    if (seen === null) return;
    // One still in the queue may have been moved in it: held is a row that was
    // not (rowAnchor.ts, MOVED KEY). One gone has a branch of its own below.
    const prev = indexOfAnchor(queue, keyOf, seen.key) < 0 ? seen : anchorThatStayed(seen, drawnRef.current, list.clientHeight, leftPlace(prevQueue.map(keyOf), queue.map(keyOf)));
    const nextIndex = indexOfAnchor(queue, keyOf, prev.key);
    if (nextIndex >= 0) {
      // Positions as measured NOW (see `startOf`): the rows that just
      // mounted above have reported their heights in this very commit;
      // placed by the estimate they were painted with, the anchor would be
      // off by the difference per row.
      const start = startOf(nextIndex);
      if (start !== null) {
        const target = anchoredScroll(prev, {
          start,
          scrollTop,
          heard: heardOf(list),
          end: list.scrollHeight - list.clientHeight,
        });
        if (target !== scrollTop) {
          list.scrollTop = target;
          movedItself();
          onShift?.(list.scrollTop - scrollTop);
          // A programmatic scrollTop assignment fires a scroll event
          // in a real browser — dispatch it ourselves so the
          // virtualizer learns the new offset the way it would have.
          // That is all the virtualizer needs. Never `measure()` here:
          // it CLEARS every measured height, the mounted rows report
          // none again (an observer speaks on a resize, a ref on a
          // mount), and each stays at the estimate — a gap under it.
          queueMicrotask(() => list.dispatchEvent(new Event("scroll")));
        }
        // Seen anew: the row where it starts now, and the scroll as the
        // browser set it, which differs from the target when it clamped it.
        arm(list, prev.key, start, nextIndex);
        return; // the anchor held
      }
    }
    // Vanished: hold the offset, and re-arm NOW on what is first
    // visible. Waiting for the next range change left a dead key armed
    // when the removal moved neither the scroll nor the window's end —
    // and the next landing above found nothing to hold. A key still in
    // the queue but not yet measurable keeps its anchor (rowAnchor.ts).
    if (nextIndex < 0) armFirstVisible(list);
    // The trigger is the queue; the values are `latest.current` above.
  }, [queue]);
  // After the compensation, which reads the commit before this one.
  useLayoutEffect(() => {
    drawnRef.current = latest.current.windowRowsOf();
  });
  // ARMING — on SCROLL POSITION, not the range's last index: a small
  // scroll may change the row being read while the last
  // index stands (the seam peer-4 found) — arming keyed on the index
  // would keep a STALE anchor through exactly the movements that
  // matter. CONTINUITY RULE: if the armed anchor's row is still in
  // the window, arming follows THAT row to its new position (updates
  // its offset) instead of re-picking the first visible — a
  // re-pick right after a compensation shift would latch a neighbor
  // and drift. A full re-pick happens only when the anchor left the
  // VIEW (real scroll) or none is armed: the window reaches past the view,
  // and a row held above it stays where it is while rows landing under it
  // push down the text being read.
  useLayoutEffect(() => {
    const { listRef, windowRowsOf, viewOf, arm, armFirstVisible } = latest.current;
    const list = listRef.current;
    if (!list) return;
    const prev = anchorRef.current;
    if (prev !== null) {
      const still = windowRowsOf().find((r) => r.key === prev.key);
      if (still && inView(still, viewOf(list))) {
        arm(list, prev.key, still.start, still.index);
        return;
      }
    }
    armFirstVisible(list);
    // Triggered by the scroll position or the range's end; the values come
    // from `latest.current` (see above).
  }, [listRef.current?.scrollTop, lastVirtualIndex]);
  // THE ANCHOR, seen anew on EVERY scroll — arming runs only on
  // re-renders, and a scroll within the window renders nothing, so between
  // armings what is remembered of the scroll goes stale. The compensation
  // does not place the row by it while the list can still scroll
  // (`anchoredScroll`), but it does when the browser pulled a shorter list
  // up, and what the virtualizer corrected is counted from the same moment.
  // The listener reads the queue the compensation last acted on
  // (`queueRef`, written in its layout effect) and the key function of the
  // last commit — refs written in effects, never during render.
  const keyOfRef = useRef(keyOf);
  useLayoutEffect(() => {
    keyOfRef.current = keyOf;
  });
  useEffect(() => {
    const { listRef, startOf, indexOfAnchor } = latest.current;
    const list = listRef.current;
    if (!list) {
      // The CONTRACT above, broken loudly: unheard, the anchor goes stale.
      console.warn("useRowAnchoring: no scroll element at mount — the anchor will not follow scrolling");
      return;
    }
    const onScroll = () => {
      const anchor = anchorRef.current;
      if (anchor === null) return;
      const index = indexOfAnchor(queueRef.current, keyOfRef.current, anchor.key);
      if (index < 0) return;
      const start = startOf(index);
      if (start !== null) latest.current.arm(list, anchor.key, start, index);
    };
    list.addEventListener("scroll", onScroll, { passive: true });
    return () => list.removeEventListener("scroll", onScroll);
    // The CONTRACT above: subscribe once. The listener reads the latest
    // queue/key/measure functions through refs, never a mount-time closure.
  }, []);
  // A row the list was brought to is the one read, though it may not be the
  // first whole one in view, nor be whole in it at all.
  return useCallback((key: string) => {
    const { listRef, startOf, indexOfAnchor, keyOf, arm } = latest.current;
    const index = indexOfAnchor(queueRef.current, keyOf, key);
    const start = index < 0 ? null : startOf(index);
    if (listRef.current && start !== null) arm(listRef.current, key, start, index);
  }, []);
}
