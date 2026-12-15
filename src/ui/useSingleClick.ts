import { useEffect, useRef, type MutableRefObject } from "react";
import { doubleClickInterval } from "../ipc/window";

/** How long a click waits for the second that would make it a double click
 * where the OS does not say: macOS's own default. */
export const DOUBLE_CLICK_WINDOW_MS = 500;

type Waiting = MutableRefObject<ReturnType<typeof setTimeout> | null>;

function drop(waiting: Waiting): void {
  if (waiting.current === null) return;
  clearTimeout(waiting.current);
  waiting.current = null;
}

/**
 * A click told apart from the double click it may begin, for a control whose
 * click and double click do two things (a card's name: open, rename): `single`
 * runs for a click that stood alone — at once for one no pointer made (a key
 * on the button: no second click is coming), else once the person's own
 * double-click window passes with no second, as the OS has it set — and never
 * for the clicks of a double click, which its own `dblclick` handles.
 *
 * While `live` is false the control's clicks do nothing, and a click still
 * waiting is dropped the moment it turns false — the control replaced by
 * what its double click began, its page off screen — as when it leaves the
 * page.
 */
export function useSingleClick(single: () => void, live: boolean): (event: { detail: number }) => void {
  const waiting: Waiting = useRef(null);
  const windowMs = useRef(DOUBLE_CLICK_WINDOW_MS);
  useEffect(() => {
    // Asked on every mount: the person may have changed it since. Until the
    // answer — or where there is none — the default stands.
    doubleClickInterval().then(
      (ms) => {
        if (ms !== null) windowMs.current = ms;
      },
      () => {},
    );
  }, []);
  useEffect(() => (live ? () => drop(waiting) : undefined), [live]);
  return (event) => {
    drop(waiting);
    if (!live) return;
    if (event.detail === 0) {
      single();
      return;
    }
    if (event.detail > 1) return;
    waiting.current = setTimeout(() => {
      waiting.current = null;
      single();
    }, windowMs.current);
  };
}
