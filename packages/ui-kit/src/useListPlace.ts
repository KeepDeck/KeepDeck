/**
 * Where a windowed list stands, told all the while, and the way back to a
 * place told before. A list drawn anew has guessed heights and starts at its
 * top: an offset alone would land beside what was read, so a place names the
 * row at the view's top edge, and is gone to again after each commit until
 * the rows are measured and the list stands there.
 */
import { useCallback, useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { headingAt } from "./listHeading";
import type { RowWindow } from "./useRowWindow";

export interface ListPlace {
  /** The item under the view's top edge. */
  key: string;
  /** How far into it the edge is, in pixels. */
  by: number;
  /** The heading it stands under, by its key; null in a list of no groups. */
  group: string | null;
  /** How far the list is scrolled: the place when that item is gone, or went
   * under another heading — it does not take the view with it. */
  top: number;
  /** How much of the kept item showed, in pixels; absent where none did, and
   * in a list that keeps none. */
  shown?: number;
}

interface ListPlaceInput<T> {
  scrollRef: RefObject<HTMLElement | null>;
  items: readonly T[];
  itemKey: (item: T) => string;
  /** Which items start a group. */
  heads: ((item: T) => boolean) | undefined;
  rowWindow: Pick<RowWindow, "items" | "totalSize" | "measureDrawn" | "rowAt" | "rowOf" | "shownOf" | "scrollTo" | "hold" | "readTotal">;
  /** The place to go to. A new object is a new ask. */
  goTo: ListPlace | null;
  onPlace: ((place: ListPlace) => void) | undefined;
  /** The key of the item that is not to be lost on the way back: rows may
   * have come between it and the place's own row. Null for none. */
  kept: string | null;
  /** Scrolls just enough to show item `index`. */
  reveal: (index: number) => void;
  /** A change of the list being played lands first. */
  settle: () => void;
}

/** What a person moves a list by: a place still being gone to is let go. */
const PERSON_MOVES = ["wheel", "touchstart", "pointerdown", "keydown"] as const;

/** Call it after whatever else scrolls the list: the place told is the one
 * the commit leaves it at. */
export function useListPlace<T>(input: ListPlaceInput<T>): void {
  const { scrollRef, goTo } = input;
  const latest = useRef(input);
  latest.current = input;
  const asked = useRef<ListPlace | null>(null);
  const going = useRef<ListPlace | null>(null);

  const tell = useCallback(() => {
    const { scrollRef, onPlace } = latest.current;
    const box = scrollRef.current;
    if (!box || !onPlace || going.current) return;
    const place = placeAt(latest.current, box.scrollTop);
    if (place) onPlace(place);
  }, []);

  useLayoutEffect(() => {
    if (goTo !== null && goTo !== asked.current) {
      asked.current = goTo;
      going.current = goTo;
      latest.current.settle();
    }
    const box = scrollRef.current;
    const place = going.current;
    if (box && place && arrives(latest.current, box, place)) {
      going.current = null;
      showKept(latest.current, place);
    }
    tell();
  });

  useEffect(() => {
    const box = scrollRef.current;
    if (!box) return;
    const letGo = () => {
      going.current = null;
    };
    box.addEventListener("scroll", tell, { passive: true });
    for (const move of PERSON_MOVES) box.addEventListener(move, letGo, { passive: true });
    return () => {
      box.removeEventListener("scroll", tell);
      for (const move of PERSON_MOVES) box.removeEventListener(move, letGo);
    };
  }, [scrollRef, tell]);
}

/** The key of the heading item `index` stands under, its own when it is one. */
function groupOf<T>({ items, itemKey, heads }: ListPlaceInput<T>, index: number): string | null {
  const heading = heads ? headingAt(items, index, heads) : null;
  return heading === null ? null : itemKey(heading);
}

function placeAt<T>(input: ListPlaceInput<T>, top: number): ListPlace | null {
  const { items, itemKey, rowWindow, kept } = input;
  const row = rowWindow.rowAt(top);
  if (!row) return null;
  // One that shows is among the rows drawn.
  const item = rowWindow.items.find(({ index }) => itemKey(items[index]) === kept);
  const shown = item ? rowWindow.shownOf(item.index) : 0;
  return { key: itemKey(items[row.index]), by: top - row.start, group: groupOf(input, row.index), top, ...(shown > 0 && { shown }) };
}

/** Shows the kept item again, when less of it shows at `place` now than did
 * when the place was told. */
function showKept<T>({ items, itemKey, rowWindow, kept, reveal }: ListPlaceInput<T>, { shown }: ListPlace): void {
  if (kept === null || shown === undefined) return;
  const index = items.findIndex((item) => itemKey(item) === kept);
  const row = index < 0 ? null : rowWindow.rowOf(index);
  // Lower than it was, it may show whole and still be less. A pixel is what
  // rounding takes.
  if (row && rowWindow.shownOf(index) < Math.min(shown, row.size) - 1) reveal(index);
}

/** Goes to `place` as the list is measured by now; true once it stands
 * there, or as near as the list goes: the row there is drawn, and no height
 * told since moves it. */
function arrives<T>(input: ListPlaceInput<T>, box: HTMLElement, place: ListPlace): boolean {
  const { items, itemKey, rowWindow } = input;
  rowWindow.measureDrawn();
  const found = items.findIndex((item) => itemKey(item) === place.key);
  const index = found >= 0 && groupOf(input, found) === place.group ? found : -1;
  const row = index < 0 ? null : rowWindow.rowOf(index);
  // Shorter than it was, the row is gone to its own foot, not past it.
  const target = row ? row.start + Math.min(place.by, Math.max(0, row.size - 1)) : place.top;
  if (Math.abs(box.scrollTop - target) >= 1) {
    rowWindow.scrollTo(target);
    // A browser says so a frame later: said as soon as this commit is over,
    // the rows there are drawn and measured before anything is painted.
    queueMicrotask(() => box.dispatchEvent(new Event("scroll")));
  }
  const there = row ?? rowWindow.rowAt(place.top);
  const drawn = !there || rowWindow.items.some((item) => item.index === there.index);
  if (!drawn || rowWindow.readTotal() !== rowWindow.totalSize) return false;
  // Rows that come above it later move it as they move what is read: the one
  // held since the list was drawn may be over them.
  if (there) rowWindow.hold(itemKey(items[there.index]));
  return true;
}
