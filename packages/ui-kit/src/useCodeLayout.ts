import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { RowWindow } from "./useRowWindow";

export const LINE_HEIGHT = 20;

export function useCodeLayout(rows: RowWindow, scrollRef: RefObject<HTMLElement | null>, wrap: boolean, mode: string) {
  // A parent DOM ref attaches after its children's layout effects. Give
  // the window one more commit before paint to subscribe in that case.
  const [attached, setAttached] = useState(false);
  const lastWrap = useRef(wrap);
  const lastMode = useRef(mode);
  const latest = useRef(rows);
  useLayoutEffect(() => {
    latest.current = rows;
  }, [rows]);
  // Install before the rows mount. A width change can shorten the line
  // spanning the viewport so much that scrollTop would pass its end.
  useLayoutEffect(() => {
    const panel = scrollRef.current;
    if (!panel) {
      setAttached(true);
      return;
    }
    let width = panel.clientWidth;
    const observer = new ResizeObserver(() => {
      if (width === panel.clientWidth) return;
      width = panel.clientWidth;
      if (lastWrap.current) latest.current.measureDrawn("reset");
    });
    observer.observe(panel);
    return () => observer.disconnect();
  }, [scrollRef, attached]);
  const first = rows.items[0]?.index;
  const last = rows.lastIndex;
  useLayoutEffect(() => {
    const panel = scrollRef.current;
    if (!panel) return;
    if (lastWrap.current !== wrap || lastMode.current !== mode) {
      lastMode.current = mode;
      lastWrap.current = wrap;
      latest.current.measureDrawn("reset");
      if (wrap) panel.scrollLeft = 0;
    } else if (wrap) {
      // During a fling the virtualizer normally defers new rows to the
      // ResizeObserver. A tall line would cover its neighbours for one
      // frame. Resolve the visible slice before paint on a range change.
      latest.current.measureDrawn();
    }
  }, [first, last, scrollRef, wrap, mode]);
}

/** Bring a logical line into the mounted slice. A persistent scrollToIndex
 * target would later pull a tall line back to its edge, undoing the
 * precise scroll to the matching glyph inside it. */
export function revealCodeLine(rows: RowWindow, panel: HTMLElement | null, index: number) {
  const row = rows.rowOf(index);
  if (!row || !panel) return;
  const top = panel.scrollTop;
  const height = panel.clientHeight;
  if (row.start >= top && row.end <= top + height) return;
  const offset = row.start - Math.max(0, (height - row.size) / 2);
  panel.scrollTop = Math.max(0, Math.min(offset, rows.readTotal() - height));
  rows.movedItself();
}
