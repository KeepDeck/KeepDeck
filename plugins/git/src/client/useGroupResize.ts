import { useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { groupLayout, resizeGroups, rowHeight, type Boundary, type GroupHeights } from "./groupHeights";
import type { Heading } from "./navigationModel";

interface Drag {
  pointer: number;
  start: number;
  pixels: number;
  boundary: Boundary;
  element: HTMLDivElement;
  preview: GroupHeights;
}

export function useGroupResize(headings: Heading[], saved: GroupHeights, save: ((value: GroupHeights) => void) | undefined,
  context: string, filtered: boolean) {
  const box = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<Drag>();
  const layout = groupLayout(headings, drag?.preview ?? saved);
  const groups = headings.filter(row => row.entries.length).map(row => row.group).join();
  useLayoutEffect(() => {
    setDrag(undefined);
  }, [context, groups, saved]);

  function space(pair: Boundary) {
    const height = (group: string) => box.current?.querySelector('[data-nav-area="' + group + '"]')?.getBoundingClientRect().height ?? 0;
    return height(pair.upper) + height(pair.lower) - 2 * rowHeight;
  }

  function cancel() {
    if (drag?.element.hasPointerCapture(drag.pointer)) drag.element.releasePointerCapture(drag.pointer);
    setDrag(undefined);
  }

  function separator(pair: Boundary) {
    return {
      role: "separator",
      tabIndex: 0,
      "aria-label": "Resize " + pair.label,
      "aria-orientation": "horizontal" as const,
      "aria-valuenow": Math.round(100 * pair.weight / pair.pair),
      title: "Drag or use the arrow keys to resize. Double-click to reset.",
      onPointerDown(event: PointerEvent<HTMLDivElement>) {
        if (event.button !== 0 || drag) return;
        event.preventDefault();
        event.stopPropagation();
        const element = event.currentTarget;
        element.focus({ preventScroll: true });
        const pixels = space(pair);
        if (pixels <= 0) return;
        element.setPointerCapture(event.pointerId);
        setDrag({ pointer: event.pointerId, start: event.clientY, pixels, boundary: pair, element, preview: saved });
      },
      onPointerMove(event: PointerEvent<HTMLDivElement>) {
        if (!drag || drag.pointer !== event.pointerId) return;
        setDrag({ ...drag, preview: resizeGroups(saved, drag.boundary, drag.pixels, event.clientY - drag.start) });
      },
      onPointerUp(event: PointerEvent<HTMLDivElement>) {
        if (!drag || drag.pointer !== event.pointerId) return;
        const next = resizeGroups(saved, drag.boundary, drag.pixels, event.clientY - drag.start);
        cancel();
        if (next !== saved) save?.(next);
      },
      onPointerCancel(event: PointerEvent<HTMLDivElement>) {
        if (drag?.pointer === event.pointerId) cancel();
      },
      onLostPointerCapture(event: PointerEvent<HTMLDivElement>) {
        if (drag?.pointer === event.pointerId) setDrag(undefined);
      },
      onDoubleClick() {
        if (!drag && Object.keys(saved).length) save?.({});
      },
      onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
        if (event.key === "Escape" && drag) {
          event.preventDefault();
          event.stopPropagation();
          cancel();
          return;
        }
        if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
        event.preventDefault();
        event.stopPropagation();
        if (drag || event.repeat) return;
        const next = resizeGroups(saved, pair, space(pair), event.key === "ArrowUp" ? -rowHeight : rowHeight);
        if (next !== saved) save?.(next);
      },
    };
  }

  return { box, layout, dragging: !!drag, separator: save && !filtered ? separator : undefined };
}
