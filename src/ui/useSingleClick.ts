import { useCallback, useEffect, useRef } from "react";
import { doubleClickInterval } from "../ipc/window";

/** How long a click waits for the second that would make it a double click
 * where the OS does not say: macOS's own default. */
export const DOUBLE_CLICK_WINDOW_MS = 500;

/** The person's double-click window as the OS has it set now — the default
 * where it cannot say. */
function doubleClickWindow(): Promise<number> {
  return doubleClickInterval().then(
    (ms) => ms ?? DOUBLE_CLICK_WINDOW_MS,
    () => DOUBLE_CLICK_WINDOW_MS,
  );
}

/**
 * A click told apart from the double click it may begin, for a control whose
 * click and double click do two things (a card's name: open, rename): `single`
 * runs for a click that stood alone — at once for one no pointer made (a key
 * on the button: no second click is coming), else once the person's own
 * double-click window passes with no second, as the OS has it set at the
 * click — and never for the clicks of a double click, which its own
 * `dblclick` handles.
 *
 * While `live` is false the control's clicks do nothing, and a click still
 * waiting is dropped the moment it turns false — the control replaced by
 * what its double click began, its page off screen — as when it leaves the
 * page.
 */
export function useSingleClick(single: () => void, live: boolean): (event: { detail: number }) => void {
  const waiting = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** Moves with each click and each drop: the OS's answer for a click no
   * longer the last arms nothing. */
  const clicks = useRef(0);
  const drop = useCallback(() => {
    clicks.current += 1;
    if (waiting.current === null) return;
    clearTimeout(waiting.current);
    waiting.current = null;
  }, []);
  useEffect(() => (live ? drop : undefined), [live, drop]);
  return (event) => {
    drop();
    if (!live) return;
    if (event.detail === 0) {
      single();
      return;
    }
    if (event.detail > 1) return;
    const click = clicks.current;
    const at = Date.now();
    void doubleClickWindow().then((windowMs) => {
      if (clicks.current !== click) return;
      waiting.current = setTimeout(
        () => {
          waiting.current = null;
          single();
        },
        Math.max(0, windowMs - (Date.now() - at)),
      );
    });
  };
}
