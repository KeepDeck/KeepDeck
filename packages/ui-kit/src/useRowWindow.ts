import { flushSync } from "react-dom";
import { useCallback, useLayoutEffect, useRef, useState, type RefObject } from "react";
import {
  elementScroll,
  observeElementOffset,
  useVirtualizer,
  type VirtualItem,
  type Virtualizer,
  type VirtualizerOptions,
} from "@tanstack/react-virtual";
import type { LaidRow, Layout } from "./foldMotion";
import { correctedScroll } from "./rowAnchor";
import { isEventNode } from "./useAwayClose";
import { movedItselfTo, scrolledTo, SPARE_ROWS, type ScrollRun } from "./spareRows";
import { useRowAnchoring } from "./useRowAnchoring";

export interface RowWindowInput<Row> {
  /** The full list, stable by identity between renders — the anchoring
   * acts on a CHANGE of this array. */
  rows: readonly Row[];
  /** A row's identity — stable across renders, and never the index: a
   * list that reorders would hand one row's measured height to whatever
   * slid into its place. Pass a module-level or memoized function; a
   * fresh arrow per render re-keys the virtualizer's measurements. */
  keyOf: (row: Row) => string;
  /** The first paint's guess at a row's height, in pixels — one number,
   * or one per row when kinds differ; corrected by measurement the
   * moment a row reports its real box. */
  estimate: number | ((row: Row) => number);
  /** The scroll container: the list itself, or the panel around it. */
  scrollRef: RefObject<HTMLElement | null>;
  /** Room at the top layers cover over row `index` (its pinned headings),
   * by the rows' heights so far: revealed upward, it stops below them, not
   * under. */
  coveredTop?: (index: number, heightOf: (index: number) => number) => number;
  /** The row the person's own change of `rows` happened at, held in place
   * (`useRowAnchoring`'s `holdKey`). */
  holdKey?: string | null;
  /** Passed to the anchoring (`useRowAnchoring`): a fold that walks the
   * hold's scroll, and hears of every compensation. */
  holdWalk?: (from: number, to: number) => boolean;
  onShift?: (by: number) => void;
}

export interface RowWindow {
  /** The mounted slice: each item's index, key and start offset. */
  items: readonly VirtualItem[];
  /** The last mounted row's index; -1 while nothing is mounted. What a
   * grower checks its paging against. */
  lastIndex: number;
  /** The last row is in the window — "in the window", not "scrolled to":
   * a list shorter than its viewport has its end in view from the first
   * paint, and a grower must hear that too. False for an empty list. */
  atEnd: boolean;
  /** The measured height of every row — the spacer's height. */
  totalSize: number;
  /** The window the list has been moved to since it mounted (a tab into a
   * window of its own, and back), null before any move: a consumer's own
   * observer of the list is made anew in it. */
  movedTo: (Window & typeof globalThis) | null;
  /** Every row as laid out now — key, start, end, in index order: the
   * final layout a fold is painted toward. The snapshot is shared until
   * the rows or their measurements change. */
  readLayout(): Layout;
  /** While a fold paints the list, a row measured for the first time must
   * not move the scroll: the virtualizer corrects it as if the row stood
   * at its FINAL place above the view, while the fold draws it elsewhere —
   * and the correction cancels the person's wheel in flight (reviewer-3,
   * task-249). On: no correction; off: the virtualizer's own rule. */
  holdSizeCorrections(on: boolean): void;
  /** To be told after each write of the scroll that is the list's own, not
   * the person's: it says nothing of how fast they scroll. */
  movedItself(): void;
  /** ONE callback for every row's ref — a fresh arrow per row would ride
   * the props and fell every row's memo on every parent render. The row
   * is resolved by its `data-index`. */
  measure(element: HTMLElement | null): void;
  /** Scroll just enough to show row `index` — nothing when it is in view
   * already — or, asked for its `start`, until its top is the view's.
   * Returns the room at the top it was kept out of (`coveredTop`).
   * Mounted or not: the window owns the offsets. */
  reveal(index: number, at?: "start"): number;
  /** Scroll the last row's foot to the viewport's foot. */
  revealEnd(): void;
  /** Take the height of every row drawn as it is now. One whose content
   * changed in this commit is told of only after it, by its observer.
   * Reset when even the unmounted rows changed (a new wrapping width).
   * Hold the first visible row across the invalidation.
   * Moved to another window: hold that row too, with no height dropped —
   * its own new height may be less than what was scrolled past of it. */
  measureDrawn(how?: "reset" | "moved"): void;
  /** The row standing at `offset`, and row `index`, by the heights measured
   * so far — rows that mounted in this very commit included. */
  rowAt(offset: number): VirtualItem | undefined;
  rowOf(index: number): VirtualItem | null;
  /** How much of row `index` shows, in pixels: what is in the box and out of
   * the room at the top that is covered over it. */
  shownOf(index: number): number;
  /** Scroll to `offset`, or as far as the list goes, and drop a reveal still
   * being corrected. */
  scrollTo(offset: number): void;
  /** Keep the row `key` where it stands when rows come or go above it, in
   * place of the row held until now. */
  hold(key: string): void;
  /** `totalSize` as measured by now: more than was drawn, once rows of this
   * commit told their heights. */
  readTotal(): number;
}

/** The virtualizer's scroll writes: a reveal goes where it says, a size
 * correction from where the list stands (`correctedScroll`). */
const writeScroll: VirtualizerOptions<HTMLElement, HTMLElement>["scrollToFn"] = (heard, options, instance) => {
  const list = instance.scrollElement;
  if (!list || !options.adjustments) return elementScroll(heard, options, instance);
  const top = correctedScroll(options.adjustments, {
    scrollTop: list.scrollTop,
    heard,
    end: list.scrollHeight - list.clientHeight,
  });
  list.scrollTo({ top, behavior: options.behavior });
};

const MOVED = "keepdeck-view-moved";

/** Said by whoever moves a mounted view into another document, once it is
 * there: `root` holds the view. Said on the page's own document, whichever
 * windows the view goes between: a window already closed runs no listener on
 * its document. A DOM event also reaches a plugin with its own bundle of this
 * kit. */
export function announceMove(root: Node): void {
  document.dispatchEvent(new CustomEvent(MOVED, { detail: root }));
}

/** virtual-core takes the window its observers and timers come from only
 * together with a new scroll element, and has no call for "the same one, in
 * another window". Handed this one anew, it drops its observers and
 * listeners, makes them in the element's window for the rows drawn, and
 * writes back the offset it last heard. `_willUpdate` is the call
 * react-virtual itself makes after every commit. */
function takeUpAnew(virtualizer: Virtualizer<HTMLElement, HTMLElement>): void {
  virtualizer.scrollElement = null;
  virtualizer._willUpdate();
}

/** An observer belongs to the window it was made in, and reports only when
 * that window renders: a list moved to another document is watched anew from
 * there. `remeasure` then takes the rows drawn in one step: told of one by
 * one, each height that changed with the width would move the scroll again by
 * all the ones before it. The other rows keep their heights: a move alone
 * changes none, and a consumer whose rows wrap to the width resets them where
 * it watches that width. */
function useFollowedWindow(virtualizer: Virtualizer<HTMLElement, HTMLElement>, remeasure: () => void): RowWindow["movedTo"] {
  const [movedTo, setMovedTo] = useState<RowWindow["movedTo"]>(null);
  // Every commit: the scroll element may be attached after the mount.
  useLayoutEffect(() => {
    const list = virtualizer.scrollElement;
    if (!list) return;
    const follow = (event: Event) => {
      const root = "detail" in event ? event.detail : null;
      const view = list.ownerDocument.defaultView;
      if (!isEventNode(root) || !root.contains(list) || !view || view === virtualizer.targetWindow) return;
      takeUpAnew(virtualizer);
      remeasure();
      setMovedTo(view);
    };
    document.addEventListener(MOVED, follow);
    return () => document.removeEventListener(MOVED, follow);
  });
  return movedTo;
}

/**
 * A windowed list's engine — the ONE place the app virtualizes: the
 * sessions browser, the artifacts list and a plugin's long lists share
 * it, so the library, the measuring and the anchoring exist once.
 *
 * Measured, not assumed: `estimate` places the first paint and the
 * scrollbar; each mounted row reports its real box, and the offsets
 * settle. The row read (`pickAnchor`) is anchored by KEY, so rows landing
 * above it (a page, a publish, a status tick) do not slide it away —
 * `useRowAnchoring`. A row scrolled out of the window is UNMOUNTED;
 * what a consumer does about focus inside it is the consumer's policy.
 */
export function useRowWindow<Row>({
  rows,
  keyOf,
  estimate,
  scrollRef,
  coveredTop,
  holdKey = null,
  holdWalk,
  onShift,
}: RowWindowInput<Row>): RowWindow {
  // Of the row revealed last: a reveal is corrected as rows are measured,
  // over the renders after it.
  const covered = useRef(0);
  /** The scroll in progress, none at rest: how many rows are kept spare
   * (`spareRows.ts`). Read as the window is drawn — the virtualizer draws it
   * again for every row that comes into reach, and once a scroll stops. */
  const scrollRun = useRef<ScrollRun | null>(null);
  const movedItself = useCallback(() => {
    if (scrollRef.current) scrollRun.current = movedItselfTo(scrollRun.current, scrollRef.current.scrollTop);
  }, [scrollRef]);
  const virtualizer = useVirtualizer<HTMLElement, HTMLElement>({
    // React can receive measurements from refs inside its own commit.
    // Only the scroll listener below needs to force a synchronous render.
    useFlushSync: false,
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: (index) => (typeof estimate === "number" ? estimate : estimate(rows[index])),
    overscan: scrollRun.current?.spare ?? SPARE_ROWS,
    observeElementOffset: (instance, heard) =>
      observeElementOffset(instance, (offset, isScrolling) => {
        const { count } = instance.options;
        scrollRun.current = isScrolling
          ? scrolledTo(scrollRun.current, offset, performance.now(), count > 0 ? instance.getTotalSize() / count : 0)
          : null;
        // The browser can move the viewport by more than one whole window
        // per frame. Waiting for the next render would expose a blank pane.
        if (isScrolling) flushSync(() => heard(offset, true));
        else heard(offset, false);
      }),
    getItemKey: useCallback((index: number) => keyOf(rows[index]), [rows, keyOf]),
    scrollPaddingStart: covered.current,
    scrollToFn: (heard, options, instance) => {
      writeScroll(heard, options, instance);
      movedItself();
    },
  });
  const latest = useRef<RowWindow>(null);
  const movedTo = useFollowedWindow(virtualizer, () => latest.current?.measureDrawn("moved"));
  // At the bottom the old spacer can clamp an upward row's growth.
  // Complete that one write after the new spacer commits, unless the
  // reader has already scrolled elsewhere.
  const pending = useRef<{ from: number; to: number } | null>(null);
  useLayoutEffect(() => {
    const list = scrollRef.current;
    const move = pending.current;
    pending.current = null;
    if (list && move && list.scrollTop === move.from) {
      list.scrollTop = move.to;
      virtualizer.scrollOffset = list.scrollTop;
      movedItself();
    }
  });
  const items = virtualizer.getVirtualItems();
  const lastIndex = items.length > 0 ? items[items.length - 1].index : -1;
  const hold = useRowAnchoring({
    listRef: scrollRef,
    queue: rows,
    keyOf,
    virtualItems: items,
    lastVirtualIndex: lastIndex,
    rowVirtualizer: virtualizer,
    holdKey,
    holdWalk,
    onShift(by) {
      onShift?.(by);
      // Another commit can mount and measure rows before the scroll event.
      // Count their height corrections from the viewport the anchor just
      // moved to, even if the browser coalesces the scroll events.
      const list = scrollRef.current;
      if (list && virtualizer.scrollOffset !== list.scrollTop) {
        virtualizer.scrollOffset = list.scrollTop;
        virtualizer.options.onChange(virtualizer, false);
      }
    },
    movedItself,
  });
  const measure = useCallback(
    (element: HTMLElement | null) => virtualizer.measureElement(element),
    // The instance is stable for the mount, so the callback is too.
    [virtualizer],
  );
  const latestCovered = useRef(coveredTop);
  latestCovered.current = coveredTop;
  /** The room covered over row `index`, by the heights measured so far. */
  const coveredOver = useCallback((index: number) => latestCovered.current?.(index, (row) => virtualizer.measurementsCache[row]?.size ?? 0) ?? 0, [virtualizer]);
  const reveal = useCallback(
    (index: number, at?: "start") => {
      // A list that grew or shrank in this very commit is told of only after
      // it, by its observer: the row is shown in the box as it is now.
      // So with a scroll not told of yet: what is enough is counted from it.
      const list = virtualizer.scrollElement;
      const heard = virtualizer.scrollOffset;
      if (list) {
        virtualizer.scrollRect = { width: list.offsetWidth, height: list.offsetHeight };
        virtualizer.scrollOffset = list.scrollTop;
      }
      covered.current = coveredOver(index);
      virtualizer.setOptions({ ...virtualizer.options, scrollPaddingStart: covered.current });
      virtualizer.scrollToIndex(index, { align: at ?? "auto" });
      // For the count alone: the anchoring takes what was heard to have grown
      // by the rows' corrections only (`anchoredScroll`).
      virtualizer.scrollOffset = heard;
      return covered.current;
    },
    // The instance is stable for the mount, so the callback is too.
    [virtualizer, coveredOver],
  );
  const revealEnd = () => {
    if (rows.length > 0) virtualizer.scrollToIndex(rows.length - 1, { align: "end" });
  };
  const snapshot = useRef<{ rows: readonly Row[]; measurements: readonly VirtualItem[]; layout: Layout } | null>(null);
  const drawn: RowWindow = {
    items,
    lastIndex,
    atEnd: rows.length > 0 && lastIndex === rows.length - 1,
    totalSize: virtualizer.getTotalSize(),
    movedTo,
    holdSizeCorrections: (on: boolean) => {
      virtualizer.shouldAdjustScrollPositionOnItemSizeChange = on ? () => false : undefined;
    },
    readLayout: () => {
      // Flush pending measurements first. TanStack replaces the cache view
      // on each rebuild, even if the total height stayed the same. Its
      // backing buffer is reused, so the fold still needs its own copy.
      const total = virtualizer.getTotalSize();
      const cache = virtualizer.measurementsCache;
      const last = snapshot.current;
      if (last?.rows === rows && last.measurements === cache && last.layout.total === total) return last.layout;
      const laid: LaidRow[] = [];
      for (let index = 0; index < rows.length; index++) {
        const item = cache[index];
        // Keys are the consumer's strings (`keyOf`).
        if (item) laid.push({ key: String(item.key), start: item.start, end: item.end });
      }
      const layout = { rows: laid, total };
      snapshot.current = { rows, measurements: cache, layout };
      return layout;
    },
    movedItself,
    measure,
    reveal,
    revealEnd,
    measureDrawn: (how) => {
      const list = scrollRef.current;
      if (!list) return;
      // Read the old geometry once. Calling getTotalSize between writes
      // would rebuild every following row for each height change.
      const top = list.scrollTop;
      const anchor = how && virtualizer.getVirtualItemForOffset(top);
      const within = anchor ? top - anchor.start : 0;
      if (how === "reset") virtualizer.measure();
      virtualizer.getTotalSize();
      const changes: [number, number][] = [];
      let shift = 0;
      for (const { index } of items) {
        const old = virtualizer.measurementsCache[index];
        const element = list.querySelector(`[data-index="${index}"]`);
        const size = element && Math.round(element.getBoundingClientRect().height);
        if (!old || !size || old.size === size) continue;
        changes.push([index, size]);
        if (old.end <= top) shift += size - old.size;
      }
      if (!changes.length && how !== "reset") return;
      // A fold owns the scroll while it runs. Otherwise keep the first
      // visible row in place with one correction for the entire batch.
      const held = virtualizer.shouldAdjustScrollPositionOnItemSizeChange;
      virtualizer.shouldAdjustScrollPositionOnItemSizeChange = () => false;
      try {
        for (const [index, size] of changes) virtualizer.resizeItem(index, size);
      } finally {
        virtualizer.shouldAdjustScrollPositionOnItemSizeChange = held;
      }
      if (anchor) {
        virtualizer.getTotalSize();
        const now = virtualizer.measurementsCache[anchor.index];
        shift = now.start + (within < now.size ? within : 0) - top;
      }
      if (!held && shift) {
        const target = correctedScroll(shift, {
          scrollTop: top,
          heard: virtualizer.scrollOffset ?? top,
          end: list.scrollHeight - list.clientHeight,
        });
        list.scrollTop = target;
        if (target > list.scrollTop + 1) pending.current = { from: list.scrollTop, to: target };
        // React draws the corrected range before the browser delivers
        // scroll. Using the old offset here mounts extra rows above it.
        virtualizer.scrollOffset = pending.current?.to ?? list.scrollTop;
        movedItself();
      }
    },
    rowAt: (offset) => virtualizer.getVirtualItemForOffset(offset),
    rowOf: (index) => {
      virtualizer.getTotalSize();
      return virtualizer.measurementsCache[index] ?? null;
    },
    shownOf: (index) => {
      virtualizer.getTotalSize();
      const [row, list] = [virtualizer.measurementsCache[index], scrollRef.current];
      if (!row || !list) return 0;
      return Math.max(0, Math.min(row.end, list.scrollTop + list.offsetHeight) - Math.max(row.start, list.scrollTop + coveredOver(index)));
    },
    hold,
    scrollTo: (offset) => virtualizer.scrollToOffset(offset),
    readTotal: () => virtualizer.getTotalSize(),
  };
  latest.current = drawn;
  return drawn;
}
