import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type Ref } from "react";
import { flushSync } from "react-dom";
import { BY_KEY } from "./focusShown";
import { movedItselfTo, scrolledTo, SPARE_ROWS, type ScrollRun } from "./spareRows";
import { HANDOFF_BOX, useFocusHandoff } from "./useFocusHandoff";

interface FixedListProps<T> {
  items: { readonly length: number; at(index: number): T | undefined };
  itemKey(item: T): string;
  rowHeight: number;
  ariaLabel: string;
  className: string;
  render(item: T, index: number, tabIndex: number): ReactNode;
  onReachEnd?(): void;
  initialTop?: number;
  /** Reapply initialTop once when the dataset changes, keeping keyed rows mounted. */
  revision?: string | number;
  listRef?: Ref<HTMLUListElement>;
  /** Reveal a new selection without taking focus from its controls. */
  revealIndex?: number;
  /** When the selection clears, return focus once to the last revealed row. */
  focusOnClear?: boolean;
  onScrollTop?(top: number, height: number): void;
}

function rowWindow(top: number, height: number, spare: number, rowHeight: number) {
  const first = Math.max(0, Math.floor(top / rowHeight));
  const last = height ? Math.ceil((top + height) / rowHeight) + spare : 0;
  return { first, last, from: Math.max(0, first - spare), height };
}

// For pages of equal-height rows. Keep revision stable across appends.
// Row offsets and keyboard destinations are arithmetic, so adding a page
// never measures, scans or rekeys the already loaded prefix.
export function FixedList<T>({
  items, itemKey, rowHeight, ariaLabel, className, render, onReachEnd, initialTop = 0,
  revealIndex, focusOnClear = false, onScrollTop, revision, listRef,
}: FixedListProps<T>) {
  const box = useRef<HTMLDivElement>(null);
  const start = useRef(initialTop);
  const run = useRef<ScrollRun | null>(null);
  const dataset = useRef(revision);
  const [range, setRange] = useState({ revision, first: 0, last: 0, from: 0, height: 0 });
  // Render the replacement at its own position on the very first commit.
  // Otherwise a large prepend unmounts the focused row before scrollTop moves.
  const { first, last, from } = range.revision === revision ? range
    : rowWindow(initialTop, range.height, SPARE_ROWS, rowHeight);
  const pending = useRef<number | null>(null);
  useFocusHandoff(box);

  const measure = useCallback((top: number, height: number, spare: number) => {
    const next = rowWindow(top, height, spare, rowHeight);
    const current = dataset.current;
    setRange(before => current === before.revision && next.first === before.first && next.last === before.last
      && next.from === before.from && height === before.height ? before : { ...next, revision: current });
  }, [rowHeight]);

  useLayoutEffect(() => {
    const list = box.current;
    if (!list) return;
    list.scrollTop = start.current;
    const resize = () => measure(list.scrollTop, list.clientHeight, SPARE_ROWS);
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(list);
    return () => observer.disconnect();
  }, [measure]);

  const reveal = useCallback((list: HTMLDivElement, index: number) => {
    const top = index * rowHeight;
    const bottom = top + rowHeight;
    if (top < list.scrollTop) list.scrollTop = top;
    else if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight;
    run.current = movedItselfTo(run.current, list.scrollTop);
    measure(list.scrollTop, list.clientHeight, SPARE_ROWS);
  }, [measure, rowHeight]);

  // Appending unrelated pages must not pull a reader back to the selection.
  const selected = revealIndex !== undefined && revealIndex >= 0 && revealIndex < items.length
    ? revealIndex : undefined;
  const previous = useRef<number | undefined>(undefined);
  useLayoutEffect(() => {
    const list = box.current;
    if (!list || dataset.current === revision) return;
    dataset.current = revision;
    pending.current = null;
    previous.current = undefined;
    start.current = initialTop;
    list.scrollTop = initialTop;
    run.current = null;
    measure(list.scrollTop, list.clientHeight, SPARE_ROWS);
  }, [revision, initialTop, measure]);
  useLayoutEffect(() => {
    const old = previous.current;
    previous.current = selected;
    const list = box.current;
    if (!list) return;
    if (selected !== undefined) {
      pending.current = null;
      reveal(list, selected);
    } else if (focusOnClear && old !== undefined && revealIndex === undefined) {
      pending.current = old;
      reveal(list, old);
    }
  }, [focusOnClear, reveal, revealIndex, selected, revision]);

  useLayoutEffect(() => {
    if (pending.current === null) return;
    const target = box.current?.querySelector<HTMLElement>('[data-index="' + pending.current + '"] [tabindex]');
    // A reveal requested in a layout effect mounts distant rows next commit.
    if (!target) return;
    pending.current = null;
    target.focus({ ...BY_KEY, preventScroll: true });
  });

  const atEnd = last > 0 && last >= items.length;
  useEffect(() => {
    if (atEnd) onReachEnd?.();
  }, [atEnd, items.length, onReachEnd]);

  function move(event: KeyboardEvent, index: number) {
    if (event.defaultPrevented || event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
    const list = box.current;
    if (!list) return;
    let next;
    switch (event.key) {
      case "ArrowUp": next = index - 1; break;
      case "ArrowDown": next = index + 1; break;
      case "Home": next = 0; break;
      case "End": next = items.length - 1; break;
      default: return;
    }
    event.preventDefault();
    if (next < 0 || next >= items.length) return;
    reveal(list, next);
    const target = list.querySelector<HTMLElement>('[data-index="' + next + '"] [tabindex]');
    if (target) target.focus({ ...BY_KEY, preventScroll: true });
    else pending.current = next;
    onScrollTop?.(list.scrollTop, list.clientHeight);
  }

  const children = [];
  for (let index = from; index < Math.min(last, items.length); index++) {
    const item = items.at(index);
    if (item === undefined) continue;
    children.push(
      <li key={itemKey(item)} data-index={index} aria-posinset={index + 1} aria-setsize={items.length}
        style={{ position: "absolute", top: index * rowHeight, height: rowHeight, width: "100%" }}
        onKeyDown={event => move(event, index)}>
        {render(item, index, first === index ? 0 : -1)}
      </li>,
    );
  }
  return (
    <div {...HANDOFF_BOX} ref={box} className={className} style={{ overflowAnchor: "none" }}
      onScroll={event => {
        const { scrollTop, clientHeight } = event.currentTarget;
        const top = Math.max(0, scrollTop);
        const speed = scrolledTo(run.current, top, performance.now(), rowHeight);
        run.current = speed;
        flushSync(() => measure(top, clientHeight, speed.spare));
        onScrollTop?.(top, clientHeight);
      }}>
      <ul ref={listRef} aria-label={ariaLabel} style={{ position: "relative", height: items.length * rowHeight, listStyle: "none", margin: 0, padding: 0 }}>
        {children}
      </ul>
    </div>
  );
}
