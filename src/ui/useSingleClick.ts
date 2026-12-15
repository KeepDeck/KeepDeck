import { useEffect, useRef } from "react";

/** How long a click waits for the second that would make it a double click:
 * the longest a person's double click takes. */
export const DOUBLE_CLICK_WINDOW_MS = 500;

/**
 * A click told apart from the double click it may begin, for a control whose
 * click and double click do two things (a card's name: open, rename): `single`
 * runs for a click that stood alone — at once for one no pointer made (a key
 * on the button: no second click is coming), else once the window passes with
 * no second — and never for the clicks of a double click, which its own
 * `dblclick` handles. Leaving the page drops a click still waiting.
 */
export function useSingleClick(single: () => void): (event: { detail: number }) => void {
  const waiting = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (waiting.current !== null) clearTimeout(waiting.current);
    },
    [],
  );
  return (event) => {
    if (waiting.current !== null) {
      clearTimeout(waiting.current);
      waiting.current = null;
    }
    if (event.detail === 0) {
      single();
      return;
    }
    if (event.detail > 1) return;
    waiting.current = setTimeout(() => {
      waiting.current = null;
      single();
    }, DOUBLE_CLICK_WINDOW_MS);
  };
}
