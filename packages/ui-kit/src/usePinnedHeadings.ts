import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { pinnedFrame, type PinnedRow } from "./pinnedFrame";

/** One level of headings pinned over a list's top edge, under those of the
 * levels outside it. */
export interface PinnedLevel {
  /** Its height; absent, its content's own, as it stands on the page. */
  height?: number;
  /** Which rows are its headings. */
  heads: (index: number) => boolean;
}

/**
 * The pinned headings kept in step with the SCROLL, not with renders: the
 * windowed list re-renders only when its range of rows changes, while the
 * push (`pinnedFrame`) runs over the last heading's height — inside one
 * row's scroll, between two renders. So every scroll event places them
 * itself: a shift is written straight onto the layer (no render per
 * scroll), and the group it heads re-renders only when the first row in
 * view changes.
 *
 * `levels`, the outermost first, as many for the life of the list. A level
 * stands right under those outside it, reads the first row in view from
 * there, and is pushed out by the next heading of its own or of theirs.
 *
 * What the browser brings into view itself, a control got to by Tab, stops
 * below them: the list's `scroll-padding` is their room.
 *
 * CONTRACT, as `useRowAnchoring`'s: the scroll element is mounted with the
 * hook and stays the same element for its life.
 */
export function usePinnedHeadings(
  scrollRef: RefObject<HTMLElement | null>,
  rows: readonly PinnedRow[],
  levels: readonly PinnedLevel[],
): { firsts: readonly number[]; heightOf: (level: number) => number; layerRef: (level: number) => (layer: HTMLDivElement | null) => void } {
  const layers = useRef<(HTMLDivElement | null)[]>([]);
  const [firsts, setFirsts] = useState<readonly number[]>(() => levels.map(() => -1));
  const latest = useRef({ rows, levels });
  // The groups the layers' shifts were last written for.
  const shown = useRef<number[]>([]);
  // How tall each level stood last: with no heading of it in view, the row
  // brought from above may well come under one.
  const talls = useRef<number[]>([]);
  // From a render (`settled`): the rows are this render's, and an empty
  // window means nothing to pin. From a scroll: the rows are the last
  // render's, and a fling past them keeps the headings until the window
  // catches up rather than dropping them for a frame.
  const place = useRef((settled: boolean) => {
    const list = scrollRef.current;
    const { rows: mounted, levels: each } = latest.current;
    if (!list || each.length === 0) return;
    let above = 0;
    const next = each.map(({ height }, at) => {
      const layer = layers.current[at] ?? null;
      const tall = height ?? layer?.offsetHeight ?? 0;
      talls.current[at] = tall || (talls.current[at] ?? 0);
      const frame = pinnedFrame(mounted, list.scrollTop + above, tall, (index) => each.slice(0, at + 1).some(({ heads }) => heads(index)));
      above += tall;
      const was = shown.current[at] ?? -1;
      if (frame.first < 0 && !settled) return was;
      // A new group from a scroll: its words come with a render, and the
      // shift waits for that render's own placing — written now, the layer
      // would stand at the new group's place for a frame still showing the
      // old group's words.
      if (settled || frame.first === was) {
        if (layer) layer.style.transform = frame.shift < 0 ? `translateY(${frame.shift}px)` : "";
        shown.current[at] = frame.first;
      }
      return frame.first;
    });
    const room = `${talls.current.reduce((sum, tall) => sum + tall, 0)}px`;
    if (list.style.scrollPaddingTop !== room) list.style.scrollPaddingTop = room;
    setFirsts((before) => (before.length === next.length && next.every((first, at) => first === before[at]) ? before : next));
  });
  useLayoutEffect(() => {
    latest.current = { rows, levels };
    place.current(true);
  });
  useEffect(() => {
    const list = scrollRef.current;
    if (!list) return;
    const onScroll = () => place.current(false);
    list.addEventListener("scroll", onScroll, { passive: true });
    return () => list.removeEventListener("scroll", onScroll);
    // The ref OBJECT is the dependency; its element is stable for the mount
    // (CONTRACT above), so this still subscribes once.
  }, [scrollRef]);
  const layerRef = useCallback(
    (level: number) => (layer: HTMLDivElement | null) => {
      layers.current[level] = layer;
    },
    [],
  );
  /** How tall a level stands on the page, by what it shows. */
  const heightOf = useCallback((level: number) => layers.current[level]?.offsetHeight ?? 0, []);
  return { firsts, heightOf, layerRef };
}
