import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, type ReactNode, type RefObject } from "react";
import { marksOf, type ChangeMarks } from "./listMotion";
import { foldSpacer } from "./foldMotion";
import type { FocusHow } from "./focusShown";
import { atListFoot, followsChange, footAfter, holdWhileOff, pinAfterCommit, pinAfterScroll } from "./followEnd";
import { useFoldMotion } from "./useFoldMotion";
import { HANDOFF_BOX, useFocusHandoff } from "./useFocusHandoff";
import { useListPlace, type ListPlace } from "./useListPlace";
import { headingIndexAt } from "./listHeading";
import { usePinnedHeadings } from "./usePinnedHeadings";
import { useRowWindow } from "./useRowWindow";

/** The elements a consumer's list is made of, when the defaults (plain
 * divs) are not its markup: a `ul` spacer with `li` items keeps a list a
 * list for the stylesheet and the accessibility tree. */
export interface VirtualListMarkup {
  /** The spacer the items are positioned in. */
  spacer?: { as?: "div" | "ul"; className?: string };
  /** The box around each item — the one the list positions and
   * measures. Its class is the consumer's: padding inside it is part of
   * the measured height, a margin would not be. */
  item?: { as?: "div" | "li"; className?: string };
}

/** One level of a grouped list's headings, pinned over its top edge. */
export interface StickyLevel<T> {
  className: string;
  /** The room it covers, its heading's real height. Absent, for a heading
   * that wraps: as tall as it is. */
  height?: number;
  /** The heading drawn for the first row in view; null for none. */
  render: (firstVisibleIndex: number) => ReactNode;
  /** Which items start a group of this level. */
  heads: (item: T) => boolean;
}

export interface VirtualListProps<T> extends VirtualListMarkup {
  items: readonly T[];
  /** A stable identity per item — never the index (see `useRowWindow`). */
  itemKey: (item: T) => string;
  /** The first paint's guess at an item's height, in pixels; corrected
   * by measurement the moment the row reports its real box. */
  estimate: number | ((item: T) => number);
  /** The item's content. The list positions and measures the box around
   * it, so the content takes no position of its own. A row that just left
   * is drawn once more while a fold rolls it up, with the item and index
   * it had before — inert, measured by nobody. */
  render: (item: T, index: number) => ReactNode;
  /** The scroll container's class — the consumer's, styled by it. */
  className: string;
  /** The list's role and accessible name — on the `ul` spacer when the
   * spacer is one, else on the scroll box. */
  role?: string;
  ariaLabel?: string;
  /** The list's id, where its role and name go — what a field that drives
   * it (a combobox's `aria-controls`) points at. */
  id?: string;
  /** Called when the window reaches the last item — the hook for a list
   * that grows as it is scrolled. */
  onReachEnd?: () => void;
  /** The item kept in view — a keyboard cursor: each time it CHANGES,
   * the list scrolls just enough to show it. Only on a change: re-showing
   * it on every render would pull the list back from wherever the person
   * scrolled to. */
  revealKey?: string | null;
  /** Which asking for `revealKey` this is, for a list that may be asked for
   * the same item twice: another number reveals it again. */
  revealNth?: number;
  /** This change of `revealKey` moves nothing: the person made it from where
   * the list stands. A list drawn anew shows its item all the same. */
  revealStays?: boolean;
  /** Reveal an item by its start: its top at the view's top, for one that
   * may be taller than the view and is read from its first line. Absent,
   * the list scrolls just enough. */
  revealAt?: "start";
  /** The item to give the keyboard: revealed, and focused once it is
   * mounted — on its control marked `data-item-focus`, else its first. A
   * new object is a new ask; `onItemFocused` says it was carried out, or
   * that the item is not in the list, and the consumer takes it back. */
  focusItem?: { key: string; how: FocusHow } | null;
  /** Told where the list stands, after each commit and scroll — not while it
   * is on its way to `goTo`. */
  onPlace?: (place: ListPlace) => void;
  /** A place told before, to stand at again: gone to until the rows there are
   * measured, or the person scrolls. A new object is a new ask. */
  goTo?: ListPlace | null;
  /** The item `revealKey` names is not lost on the way back to a place it
   * showed at: where rows that came since push it out, the list goes on just
   * enough to show it. */
  goToKeeps?: boolean;
  onItemFocused?: () => void;
  /** Headings pinned over the list's top edge, drawn from the first row
   * in view — a grouped list's "which group am I in" — the outermost level
   * first, each next one right under it. As many levels for the list's
   * life. Items are placed absolutely, so CSS `position: sticky` cannot
   * reach one of them; this is the one sticky layer, over every item, taking
   * no room of its own. A row revealed upward stops below them, and the next
   * heading of a level, or of one outside it, reaching its place pushes it
   * out ahead of it (`pinnedFrame`) instead of sliding under it. */
  sticky?: readonly StickyLevel<T>[];
  /** The consumer's token for a change the person made (a fold): when it
   * changes with the items, that change is played out as a fold
   * (`useFoldMotion`), and the item it happened after (the heading folded)
   * holds its place — the rows it opens go below it, never above the
   * viewport. Any value
   * compared by identity; absent, the list never eases. It must change by
   * the person's act ONLY: a change written by anyone else under it would
   * be eased and held as theirs, the list scrolling to its place. */
  easeKey?: unknown;
  /** The consumer's token for how its items are laid out: when it changes,
   * every item drawn is measured in that same commit. For a turn of the
   * layout that changes several items' heights at once — told of only after
   * the commit, they lie over one another for a frame. Compared by identity;
   * absent, the list measures as it always does. */
  layoutKey?: unknown;
  /** A list that grows at its foot (a thread): while the view stands at
   * the end, rows added keep it there — the newest row in sight, as a
   * chat holds it. Scrolled away from the end, an addition moves nothing.
   * The person's own change (`easeKey`) stays where its fold holds it. */
  followEnd?: boolean;
  /** Told whether the view stands at the list's foot, each time the answer
   * changes — the same answer `followEnd` follows by, so a row followed is
   * never reported as left behind while it is measured. Nothing is said
   * while the list does not follow. */
  onFootChange?: (atFoot: boolean) => void;
}

/**
 * What the latest change of the rows is (`marksOf`): the person's — a
 * change of `easeKey` with the items, which moves and holds the item it
 * happened after — or anyone else's, which lands still. Held per CHANGE of
 * the rows, written during render idempotently: a second render of the
 * same items keeps the marks; a fresh array of the same rows is a change
 * of nobody's, and holds nothing.
 */
function useChangeMarks<T>(items: readonly T[], itemKey: (item: T) => string, easeKey: unknown): ChangeMarks {
  const track = useRef<{ items: readonly T[]; easeKey: unknown; marks: ChangeMarks } | null>(null);
  if (track.current === null) {
    track.current = { items, easeKey, marks: STILL };
  } else if (easeKey === undefined && track.current.easeKey === undefined) {
    // A list that never eases (no token) pays nothing per change.
    track.current.items = items;
  } else if (track.current.items !== items) {
    const previous = track.current;
    track.current = {
      items,
      easeKey,
      marks: marksOf(previous.items.map(itemKey), items.map(itemKey), previous.easeKey !== easeKey),
    };
  }
  return track.current.marks;
}

const NO_LEVELS: readonly never[] = [];

const STILL: ChangeMarks = { eased: false, held: null };

/**
 * The windowed list as a component: the scroll container, a spacer the
 * height of every item, and only the items in view (plus a few beyond)
 * mounted, absolutely positioned inside it. The engine is `useRowWindow`;
 * the keyboard's place is kept by `useFocusHandoff` when a focused row
 * scrolls out. A consumer whose rows must own their own element, or whose
 * window drives more than a list (the sessions browser's lane paging),
 * drives those directly with its own markup.
 */
export function VirtualList<T>({
  items,
  itemKey,
  estimate,
  render,
  className,
  role,
  ariaLabel,
  id,
  onReachEnd,
  revealKey = null,
  revealNth,
  revealStays = false,
  revealAt,
  focusItem = null,
  onItemFocused,
  onPlace,
  goTo = null,
  goToKeeps = false,
  sticky = NO_LEVELS,
  easeKey,
  layoutKey,
  spacer,
  item,
  followEnd = false,
  onFootChange,
}: VirtualListProps<T>) {
  const RowContent = useMemo(() => rowContentOf<T>(), []);
  const scrollRef = useRef<HTMLDivElement>(null);
  const marks = useChangeMarks(items, itemKey, easeKey);
  // The fold's hand-offs reach it through a ref: the anchoring is set up
  // before the fold, which needs the layout the window lays out.
  const foldRef = useRef<ReturnType<typeof useFoldMotion<T>> | null>(null);
  /** The heading of `level` over item `index`, by its own index; -1 with
   * none there, or for that heading itself. */
  const headingOver = (level: number, index: number) => {
    const heading = headingIndexAt(items, index, (one) => sticky.slice(0, level + 1).some(({ heads }) => heads(one)));
    return heading >= 0 && heading < index && sticky[level].heads(items[heading]) ? heading : -1;
  };
  const pinnedHeightRef = useRef<(level: number, heading: number) => number | null>(() => null);
  const rowWindow = useRowWindow({
    rows: items,
    keyOf: itemKey,
    estimate,
    scrollRef,
    coveredTop: (index, heightOf) =>
      sticky.reduce((covered, { height }, at) => {
        if (height !== undefined) return covered + height;
        const heading = headingOver(at, index);
        // One shown there is as tall as it stands; else as its own item was
        // measured, or is guessed to be until it is drawn.
        return heading < 0 ? covered : covered + (pinnedHeightRef.current(at, heading) ?? heightOf(heading));
      }, 0),
    holdKey: marks.held,
    holdWalk: (from, to) => foldRef.current?.takeWalk(from, to) ?? false,
    onShift: (by) => foldRef.current?.shifted(by),
  });
  const fold = useFoldMotion<T>({
    items,
    eased: marks.eased,
    readLayout: rowWindow.readLayout,
    folds: easeKey !== undefined,
    scrollRef,
    overscan: FOLD_OVERSCAN_PX,
    movedItself: rowWindow.movedItself,
  });
  foldRef.current = fold;
  // Set as this render draws — the rows it mounts are measured in its own
  // commit, before any effect could say so.
  rowWindow.holdSizeCorrections(fold.frame !== null);
  // A focused row scrolled out keeps the keyboard's place on the list.
  useFocusHandoff(scrollRef);
  const laidOut = useRef(layoutKey);
  useLayoutEffect(() => {
    if (laidOut.current === layoutKey) return;
    laidOut.current = layoutKey;
    rowWindow.measureDrawn();
  });

  const { atEnd, revealEnd } = rowWindow;
  /** The item just revealed right below its headings, until they are drawn
   * over it. One that stands lower needs no more. */
  const revealed = useRef<{ items: readonly T[]; index: number; at?: "start" } | null>(null);
  const reveal = (index: number, at?: "start") => {
    const covered = rowWindow.reveal(index, at);
    const top = (rowWindow.rowOf(index)?.start ?? 0) - (scrollRef.current?.scrollTop ?? 0);
    revealed.current = top <= covered + 1 ? { items, index, at } : null;
  };
  useFollowEnd(scrollRef, followEnd, items, itemKey, marks.eased, revealEnd, onFootChange);
  useEffect(() => {
    if (atEnd) onReachEnd?.();
  }, [atEnd, items.length, onReachEnd]);

  // The reveal's render inputs, read through a ref: the effect below is
  // triggered by a CHANGE of revealKey or revealNth alone (see the props),
  // and a render with the same two must never scroll even when its items changed.
  const revealRef = useRef({ fold, items, itemKey, reveal, revealAt, revealStays });
  revealRef.current = { fold, items, itemKey, reveal, revealAt, revealStays };
  const drawn = useRef(false);
  // In the layout phase: the frame painted is already scrolled — a passive
  // effect paints one frame with the cursor out of view first, a stutter
  // on every held arrow key.
  useLayoutEffect(() => {
    const latest = revealRef.current;
    const stays = latest.revealStays && drawn.current;
    drawn.current = true;
    if (revealKey === null || stays) return;
    const index = latest.items.findIndex((it) => latest.itemKey(it) === revealKey);
    // A key not (yet) among the items is not revealed later: the key must
    // name an item of the same render that sets it. A fold in flight lands
    // first: the reveal reads the final layout, and so must the scroll.
    if (index >= 0) {
      latest.fold.settle();
      latest.reveal(index, latest.revealAt);
    }
  }, [revealKey, revealNth]);

  useFocusItem(scrollRef, focusItem, items, itemKey, onItemFocused, (index) => {
    fold.settle();
    reveal(index);
  });

  // Taken to a place it was left at, the list stands there, not at the item…
  useLayoutEffect(() => {
    if (goTo !== null) revealed.current = null;
  }, [goTo]);
  // …unless it is to keep that one. The last of what scrolls the list: it
  // tells where the others left it.
  useListPlace({ scrollRef, items, itemKey, heads: sticky[0]?.heads, rowWindow, goTo, onPlace, kept: goToKeeps ? revealKey : null, reveal, settle: fold.settle });

  const frame = fold.frame;
  const pinned = usePinnedHeadings(
    scrollRef,
    // During a fold the pinned headings read what is DRAWN, ghosts and all.
    frame ? frame.occupancy : rowWindow.items,
    sticky.map(({ height, heads }) => ({ height, heads: (index) => heads(items[index]) })),
  );

  pinnedHeightRef.current = (level, heading) => {
    const first = pinned.firsts[level] ?? -1;
    return first >= 0 && (first === heading || headingOver(level, first) === heading) ? pinned.heightOf(level) : null;
  };
  // An item revealed under a heading never drawn stopped below its guessed
  // height; once that heading is pinned, it is shown again by the true one.
  useLayoutEffect(() => {
    const last = revealed.current;
    if (last === null) return;
    if (last.items === items) {
      const over = sticky.flatMap(({ height }, level) => (height === undefined ? [[level, headingOver(level, last.index)] as const] : [])).filter(([, heading]) => heading >= 0);
      if (over.some(([level, heading]) => pinnedHeightRef.current(level, heading) === null)) return;
      if (over.length > 0) rowWindow.reveal(last.index, last.at);
    }
    revealed.current = null;
  });

  const { layerRef } = pinned;
  const layerRefs = useMemo(() => Array.from({ length: sticky.length }, (_, at) => layerRef(at)), [layerRef, sticky.length]);

  const Spacer = spacer?.as ?? "div";
  const Item = item?.as ?? "div";
  // The name and role go on the list itself: a `ul` spacer IS the list a
  // reader walks, and a label on the generic scroll box around it is not
  // announced.
  const named = { role, "aria-label": ariaLabel, id };
  const spacerIsList = Spacer === "ul";
  // Only the rows in view are on the page: each says its place in the whole.
  const placeOf = (index: number) => (Item === "li" ? { "aria-posinset": index + 1, "aria-setsize": items.length } : {});
  return (
    // Focusable by script only — the handoff's landing, never a Tab stop.
    <div
      className={className}
      ref={scrollRef}
      {...(spacerIsList ? {} : named)}
      {...HANDOFF_BOX}
      // The list keeps the reader's place itself (`useRowAnchoring`), and a
      // fold paints the spacer over time: the browser's own scroll anchoring
      // would answer both a second time.
      style={{ overflowAnchor: "none" }}
    >
      {pinned.firsts.some((first) => first >= 0) && (
        // Zero tall, so it pushes nothing down; its content hangs over the
        // rows below it, pinned to the scroll box's top while they scroll.
        <div style={{ position: "sticky", top: 0, height: 0, zIndex: 1 }}>
          {sticky.map((level, at) => (
            // One pushed out goes under those outside it.
            <div key={level.className} className={level.className} ref={layerRefs[at]} style={{ position: "relative", zIndex: sticky.length - at }}>
              {pinned.firsts[at] >= 0 && level.render(pinned.firsts[at])}
            </div>
          ))}
        </div>
      )}
      <Spacer
        className={spacer?.className}
        style={{
          height: `${frame ? foldSpacer(frame, scrollRef.current?.scrollTop ?? 0, scrollRef.current?.clientHeight ?? 0) : rowWindow.totalSize}px`,
          position: "relative",
        }}
        {...(spacerIsList ? named : {})}
      >
        {/* One list of keyed items, in a fold as out of it: a row that stays is
            the same element, and the focus on it stays too. */}
        {frame ? (
          [
            ...frame.rows
              .filter((row) => row.box === null)
              .map((row) => (
                <Item key={row.key} ref={rowWindow.measure} data-index={row.index} {...placeOf(row.index)} className={item?.className} style={placed(row.top)}>
                  <RowContent item={items[row.index]} index={row.index} render={render} />
                </Item>
              )),
            ...frame.boxes.map((box) => (
              // One clipping box per place the rows changed: the group
              // unrolls from under its heading, or rolls up into it. CLIP,
              // not hidden: a hidden box is a scroll container, and takes
              // the person's wheel for itself (reviewer-3, task-249).
              <div key={`fold:${box.segment}`} style={{ position: "absolute", top: box.top, left: 0, width: "100%", height: box.height, overflow: "clip" }}>
                {frame.rows
                  .filter((row) => row.box === box.segment)
                  .map((row) => (
                    <Item key={row.key} ref={rowWindow.measure} data-index={row.index} {...placeOf(row.index)} className={item?.className} style={placed(row.top)}>
                      <RowContent item={items[row.index]} index={row.index} render={render} />
                    </Item>
                  ))}
                {frame.ghosts
                  .filter((ghost) => ghost.segment === box.segment)
                  .map((ghost) => {
                    const left = fold.ghost(ghost.key);
                    // A row that left, drawn as it was until the fold ends:
                    // measured by nobody, reached by nothing — rendered
                    // with its index from before the change.
                    return left === undefined ? null : (
                      <Item key={`ghost:${ghost.key}`} className={item?.className} style={{ ...placed(ghost.top), pointerEvents: "none" }} inert aria-hidden>
                        <RowContent item={left.item} index={left.index} render={render} />
                      </Item>
                    );
                  })}
              </div>
            )),
          ]
        ) : (
          rowWindow.items.map((slot) => (
            <Item key={slot.key} ref={rowWindow.measure} data-index={slot.index} {...placeOf(slot.index)} className={item?.className} style={placed(slot.start)}>
              <RowContent item={items[slot.index]} index={slot.index} render={render} />
            </Item>
          ))
        )}
      </Spacer>
    </div>
  );
}

/**
 * `followEnd` applied (its rules: `followEnd.ts`): after every commit, in
 * the layout phase so the frame painted is already there, a change is
 * followed or not, and where the view stands is noted for the next. Read
 * after every commit as well as on every scroll: rows measured taller
 * than their guess and a fold grow the list with no scroll event at all,
 * and a flag kept from before them would throw the view to the foot on
 * the next render (reviewer-2, task-295).
 */
function useFollowEnd<T>(
  scrollRef: RefObject<HTMLElement | null>,
  on: boolean,
  items: readonly T[],
  itemKey: (item: T) => string,
  eased: boolean,
  revealEnd: () => void,
  onFootChange: ((atFoot: boolean) => void) | undefined,
) {
  const atFoot = useRef(false);
  const told = useRef<boolean | null>(null);
  const tell = useRef(onFootChange);
  tell.current = onFootChange;
  const stand = useCallback((now: boolean) => {
    atFoot.current = now;
    if (told.current === now) return;
    told.current = now;
    tell.current?.(now);
  }, []);
  const pinned = useRef(false);
  /** The lowest the view has stood since it was held at the foot. */
  const peak = useRef(0);
  const seen = useRef(items);
  useEffect(() => {
    const box = scrollRef.current;
    if (!on || !box) return;
    const onScroll = () => {
      const after = pinAfterScroll({ pinned: pinned.current, scrollTop: box.scrollTop, peak: peak.current });
      pinned.current = after.pinned;
      peak.current = after.peak;
      stand(footAfter({ pinned: pinned.current, readAtFoot: atListFoot(box) }));
    };
    box.addEventListener("scroll", onScroll, { passive: true });
    return () => box.removeEventListener("scroll", onScroll);
  }, [on, scrollRef, stand]);
  useLayoutEffect(() => {
    const box = scrollRef.current;
    const kept = holdWhileOff({ on, pinned: pinned.current, atFoot: atFoot.current });
    pinned.current = kept.pinned;
    atFoot.current = kept.atFoot;
    if (!on || !box) return;
    const before = seen.current;
    const changed = before !== items;
    const sameRows = !changed || (before.length === items.length && items.every((item, i) => itemKey(item) === itemKey(before[i])));
    seen.current = items;
    const followed = followsChange({ on, changed, sameRows, atStart: box.scrollTop <= 0, wasAtFoot: atFoot.current, eased });
    if (followed) revealEnd();
    pinned.current = pinAfterCommit({ pinned: pinned.current, followed, eased: changed && eased });
    // `peak` is the scroll events' alone: the list commits inside a scroll
    // event, before the handler hears it, and a commit writing it would
    // hide the very move up the handler is there to see.
    stand(footAfter({ pinned: pinned.current, readAtFoot: atListFoot(box) }));
  });
}

/** `focusItem` carried out: the item revealed once per ask, and its control
 * focused at the first commit that has it — the window mounts a row far away
 * only after the scroll. */
function useFocusItem<T>(
  scrollRef: RefObject<HTMLElement | null>,
  ask: { key: string; how: FocusHow } | null,
  items: readonly T[],
  itemKey: (item: T) => string,
  onDone: (() => void) | undefined,
  reveal: (index: number) => void,
) {
  const revealed = useRef<typeof ask>(null);
  useLayoutEffect(() => {
    if (ask === null) return;
    const index = items.findIndex((item) => itemKey(item) === ask.key);
    if (index < 0) return onDone?.();
    if (revealed.current !== ask) {
      revealed.current = ask;
      reveal(index);
    }
    const row = scrollRef.current?.querySelector(`[data-index="${index}"]`);
    const control = row?.querySelector<HTMLElement>("[data-item-focus]") ?? row?.querySelector<HTMLElement>("button, a[href]");
    if (!control) return;
    control.focus({ ...ask.how, preventScroll: true });
    onDone?.();
  });
}

/** How far past the view a fold mounts what it draws — the window's
 * overscan, in pixels. */
const FOLD_OVERSCAN_PX = 200;

/** An item's box, at `top` within what holds it. */
function placed(top: number) {
  return { position: "absolute", top: 0, left: 0, width: "100%", transform: `translateY(${top}px)` } as const;
}

/**
 * An item's content, rendered again only when its item, index or the
 * consumer's render changes. A fold draws the list once a frame — only
 * the boxes around the rows move, and the rows themselves (a task row's
 * controls, its labels) are not built again ten times over.
 *
 * Made once per list, for that list's item type: `memo` of a generic
 * component keeps no type parameter, so one shared component could only
 * have been asserted back into shape.
 */
function rowContentOf<T>() {
  return memo(function RowContent({
    item,
    index,
    render,
  }: {
    item: T;
    index: number;
    render: (item: T, index: number) => ReactNode;
  }) {
    return <>{render(item, index)}</>;
  });
}

export { FixedList } from "./FixedList";
