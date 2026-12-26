import { useCallback, useState } from "react";
import { badgeRests } from "../../presentation/stats/embersField";

/**
 * Whether one badge rests, by the one observer it has: a full gallery is a
 * wall of badges, each with its own motion, and the dialog shows a few rows
 * at a time. What nobody is looking at costs nothing.
 *
 * `observe` goes on the element that says whether the badge is in sight —
 * the ember canvas where there is one, since it reaches past the card.
 *
 * The viewport is the right root even though the scroller is the dialog
 * body: an intersection rect is clipped by every clipping ancestor on the
 * way up, and the body is one of them.
 */
export function useBadgeRest(windowHidden: boolean): {
  observe: (element: Element | null) => (() => void) | undefined;
  rests: boolean;
} {
  const [offscreen, setOffscreen] = useState(false);
  const observe = useCallback((element: Element | null) => {
    if (!element || typeof IntersectionObserver === "undefined") return undefined;
    const gate = new IntersectionObserver((entries) => {
      setOffscreen(!(entries[entries.length - 1]?.isIntersecting ?? true));
    });
    gate.observe(element);
    return () => gate.disconnect();
  }, []);
  return { observe, rests: badgeRests(offscreen, windowHidden) };
}
