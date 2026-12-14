import { useState, type FocusEvent } from "react";

/** Whether the page's focus is inside an element, and the handlers on that
 * element that hear it go in and out. */
export interface FocusInside {
  inside: boolean;
  onFocus(event: FocusEvent<HTMLElement>): void;
  onBlur(event: FocusEvent<HTMLElement>): void;
}

/**
 * Whether the page's focus is inside a pane's tile — observed, never moved:
 * nothing here takes the focus anywhere or decides what its being in or out
 * means. A focus that lands in the tile's element puts it in; one leaving
 * for an element still inside keeps it in; one leaving for anywhere else —
 * a field of the page or of a docked panel, a menu laid over the page — or
 * for nowhere the page can name (`relatedTarget` null: the page's body, a
 * plugin's frame, the window itself losing the OS's focus) puts it out. By
 * the DOM, not by React's tree: what a tile portals out of itself is
 * outside it.
 */
export function useFocusInside(): FocusInside {
  const [inside, setInside] = useState(false);
  return {
    inside,
    onFocus: (event) => setInside(event.currentTarget.contains(event.target)),
    onBlur: (event) => setInside(event.currentTarget.contains(event.relatedTarget)),
  };
}
