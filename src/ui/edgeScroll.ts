import { browserClock } from "@keepdeck/ui-kit/tween";

/** How near a list's edge a drag scrolls it, px; in a list too low for two
 * such bands, a quarter of its height. */
export const EDGE_SCROLL_BAND_PX = 48;

/** The speed at the edge itself, and past it, px a second. */
export const EDGE_SCROLL_MAX = 1200;

/** How fast a list from `top` to `bottom` scrolls under a drag at `y`, px a
 * second: up is negative, zero away from both edges, faster the nearer. */
export function edgeScrollSpeed(y: number, { top, bottom }: { top: number; bottom: number }): number {
  const band = Math.min(EDGE_SCROLL_BAND_PX, (bottom - top) / 4);
  if (band <= 0) return 0;
  const depth = (edge: number) => Math.min(1, Math.max(0, edge / band));
  return EDGE_SCROLL_MAX * (depth(y - (bottom - band)) - depth(top + band - y));
}

/** The box a press on `target` scrolls: the nearest around it with more in
 * it than it shows. */
export function scrollerOf(target: EventTarget | null): HTMLElement | null {
  for (let at = target instanceof Element ? target : null; at; at = at.parentElement) {
    if (!(at instanceof HTMLElement) || at.scrollHeight <= at.clientHeight) continue;
    if (/^(auto|scroll)$/.test(getComputedStyle(at).overflowY)) return at;
  }
  return null;
}

/** Scrolls `scroller` while the drag it is told of stays near its top or
 * bottom, a step a frame, the pointer moving or not; `onScrolled` runs once
 * the page has drawn a step. */
export function edgeScroll(scroller: HTMLElement, onScrolled: () => void): { at(point: { x: number; y: number }): void; stop(): void } {
  let point = { x: 0, y: 0 };
  let frame: number | null = null;
  let last = 0;
  /** The part of a pixel not scrolled yet. */
  let owed = 0;
  let stepped = false;
  let stopped = false;

  const step = () => {
    frame = null;
    if (stepped) {
      stepped = false;
      onScrolled();
      if (stopped) return;
    }
    const box = scroller.getBoundingClientRect();
    const speed = point.x >= box.left && point.x <= box.right ? edgeScrollSpeed(point.y, box) : 0;
    if (speed === 0) return;
    const now = browserClock.now();
    // A page that stood still for a while goes on from here, not by a leap.
    owed += (speed * Math.min(now - last, 50)) / 1000;
    last = now;
    const whole = Math.trunc(owed);
    if (whole !== 0) {
      owed -= whole;
      const before = scroller.scrollTop;
      scroller.scrollTop = before + whole;
      // At its end: the next move asks again.
      if (scroller.scrollTop === before) return;
      stepped = true;
    }
    frame = browserClock.frame(step);
  };

  return {
    at: (next) => {
      point = next;
      if (stopped || frame !== null) return;
      last = browserClock.now();
      owed = 0;
      frame = browserClock.frame(step);
    },
    stop: () => {
      stopped = true;
      if (frame !== null) browserClock.cancel(frame);
      frame = null;
    },
  };
}
