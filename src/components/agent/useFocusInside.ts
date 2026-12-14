import { useState, type FocusEvent } from "react";

/** Whether the page's focus is inside an element, and the handlers on that
 * element that hear it go in and out. */
export interface FocusInside {
  inside: boolean;
  onFocus(event: FocusEvent<HTMLElement>): void;
  onBlur(event: FocusEvent<HTMLElement>): void;
}

/** Whether `target` is inside `element` and not `element` itself. */
const within = (element: HTMLElement, target: EventTarget | null) =>
  target !== element && target instanceof Node && element.contains(target);

/**
 * Whether the page's focus is inside a pane's tile — observed, never moved:
 * nothing here takes the focus anywhere or decides what its being in or out
 * means. A focus that lands on an element in the tile puts it in; one
 * leaving for an element still in it keeps it in; one leaving for anywhere
 * else — a field of the page or of a docked panel, a menu laid over the
 * page — or for nowhere the page can name (`relatedTarget` null: the page's
 * body, a plugin's frame, the window itself losing the OS's focus) puts it
 * out. The tile's own element is not in it: it takes the focus a press on
 * its frame or header gives it, and a key there reaches no terminal. By the
 * DOM, not by React's tree: what a tile portals out of itself is outside it.
 */
export function useFocusInside(): FocusInside {
  const [inside, setInside] = useState(false);
  return {
    inside,
    onFocus: (event) => setInside(within(event.currentTarget, event.target)),
    onBlur: (event) => setInside(within(event.currentTarget, event.relatedTarget)),
  };
}
