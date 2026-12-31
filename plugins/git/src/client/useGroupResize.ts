import { useRef, type KeyboardEvent } from "react";
import { useResizeDrag } from "./useResizeDrag";
import { groupLayout, resizeGroups, rowHeight, type Boundary, type GroupHeights } from "./groupHeights";
import type { Heading } from "./navigationModel";

function resizeArrow(event: KeyboardEvent) {
  if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
  event.preventDefault();
  event.stopPropagation();
  return event.key === "ArrowUp" ? -rowHeight : rowHeight;
}

type Pair = { boundary: Boundary; pixels: number };

export function useGroupResize(headings: Heading[], saved: GroupHeights, save: ((value: GroupHeights) => void) | undefined,
  context: string, filtered: boolean) {
  const box = useRef<HTMLDivElement>(null);
  const groups = headings.filter(row => row.entries.length).map(row => row.group).join();
  const { drag, bind } = useResizeDrag("y", context + ":" + groups, saved, commit, () => {
    if (Object.keys(saved).length) save?.({});
  });
  const preview = drag ? resizeGroups(saved, drag.pair.boundary, drag.pair.pixels, drag.delta) : saved;
  const layout = groupLayout(headings, preview);

  function space(pair: Boundary) {
    const height = (group: string) => box.current?.querySelector('[data-nav-area="' + group + '"]')?.getBoundingClientRect().height ?? 0;
    return height(pair.upper) + height(pair.lower) - 2 * rowHeight;
  }

  function commit({ boundary, pixels }: Pair, delta: number) {
    const next = resizeGroups(saved, boundary, pixels, delta);
    if (next !== saved) save?.(next);
  }

  function separator(pair: Boundary) {
    return {
      role: "separator",
      tabIndex: 0,
      "aria-label": "Resize " + pair.label,
      "aria-orientation": "horizontal" as const,
      "aria-valuenow": Math.round(100 * pair.weight / pair.pair),
      title: "Drag or use the arrow keys to resize. Double-click to reset.",
      // WebKit otherwise scrolls the panel under the captured pointer.
      onKeyDownCapture: drag ? resizeArrow : undefined,
      ...bind(() => {
        const pixels = space(pair);
        return pixels > 0 ? { boundary: pair, pixels } : undefined;
      }, event => {
        const delta = resizeArrow(event);
        if (delta && !event.repeat) commit({ boundary: pair, pixels: space(pair) }, delta);
      }),
    };
  }

  return { box, layout, dragging: !!drag, separator: save && !filtered ? separator : undefined };
}
