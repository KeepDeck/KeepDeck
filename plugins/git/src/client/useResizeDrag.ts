import { useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";

type Capture<T> = { element: HTMLDivElement; id: number; start: number; pair: T };
type Pointer = PointerEvent<HTMLDivElement>;

// Keep the pair measured at pointer-down. Only release commits a delta.
export function useResizeDrag<T>(axis: "x" | "y", context: string | number, saved: object | undefined,
  commit: (pair: T, delta: number) => void, reset: () => void) {
  const active = useRef<Capture<T> | null>(null);
  const [drag, setDrag] = useState<{ pair: T; delta: number }>();

  function release() {
    const capture = active.current;
    active.current = null;
    if (capture?.element.hasPointerCapture?.(capture.id)) capture.element.releasePointerCapture(capture.id);
  }

  useLayoutEffect(() => {
    setDrag(undefined);
    return release;
  }, [context, saved]);

  function coordinate(event: Pointer) {
    return axis === "x" ? event.clientX : event.clientY;
  }

  function owner(event: Pointer) {
    const capture = active.current;
    return capture?.id === event.pointerId && capture.element === event.currentTarget ? capture : undefined;
  }

  function cancel() {
    release();
    setDrag(undefined);
  }

  function bind(measure: () => T | undefined, keyboard: (event: KeyboardEvent<HTMLDivElement>) => void) {
    return {
      onPointerDown(event: Pointer) {
        if (event.button !== 0 || active.current) return;
        event.preventDefault();
        event.stopPropagation();
        const element = event.currentTarget;
        element.focus({ preventScroll: true });
        const pair = measure();
        if (pair === undefined) return;
        element.setPointerCapture(event.pointerId);
        active.current = { element, id: event.pointerId, start: coordinate(event), pair };
        setDrag({ pair, delta: 0 });
      },
      onPointerMove(event: Pointer) {
        const capture = owner(event);
        if (capture) setDrag({ pair: capture.pair, delta: coordinate(event) - capture.start });
      },
      onPointerUp(event: Pointer) {
        const capture = owner(event);
        if (!capture) return;
        cancel();
        commit(capture.pair, coordinate(event) - capture.start);
      },
      onPointerCancel(event: Pointer) {
        if (owner(event)) cancel();
      },
      onLostPointerCapture(event: Pointer) {
        if (owner(event)) {
          active.current = null;
          setDrag(undefined);
        }
      },
      onDoubleClick() {
        if (!active.current) reset();
      },
      onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
        if (!active.current) return keyboard(event);
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        cancel();
      },
    };
  }

  return { drag, bind };
}
