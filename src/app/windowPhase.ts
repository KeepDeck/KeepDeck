/**
 * The window's phase on the page, and the shell laid by it.
 *
 * The window's machine says whether the window is settled, which settled
 * window it is and the size of its web view; the page hears it through
 * `window_subscribe`. On each phase heard, and on each resize of the page's
 * window, the shell's box is decided anew (`shellBox`) and set: standing in
 * the view, the root holds its width and height in two variables, which
 * `.deck` takes its size from; following the viewport, the root holds none.
 *
 * In the same synchronous run as the variables, this owner holds the fact
 * "the shell stands in the view of the settled window `n`": `n`, or none. So
 * whoever reads the fact — a measure of the stage, in a frame — reads it of
 * the shell that frame is laid in, and never compares the viewport with the
 * view itself.
 */
import type { WindowPhase } from "../ipc/generated/window/WindowPhase";
import { log } from "../ipc/log";
import type { windowSubscribe } from "../ipc/window";
import { shellBox } from "../presentation/stage/shellBox";
import { keepSubscribed } from "./keptSubscription";

/** The root's variables the shell's width and height stand in. */
export const SHELL_WIDTH = "--kd-shell-width";
export const SHELL_HEIGHT = "--kd-shell-height";

/** The window's door the phase is heard through. */
export interface WindowPhaseDoors {
  subscribe: typeof windowSubscribe;
}

export interface WindowPhaseOnPage {
  /** Hear the window's phase, and lay `page`'s shell by it and by its
   *  window's viewport, from now on; a subscription that failed is made
   *  again. Once per page life. */
  start(page: Document): void;
  /** The settled window whose view the shell stands in now; none while it
   *  follows the viewport. */
  inView(): number | null;
  /** Be told each time the shell is laid anew: a phase heard, a resize. */
  subscribe(listener: () => void): () => void;
  dispose(): void;
}

export function createWindowPhase(doors: WindowPhaseDoors): WindowPhaseOnPage {
  let page: Document | null = null;
  let phase: WindowPhase | null = null;
  let inView: number | null = null;
  const listeners = new Set<() => void>();
  let unlisten: (() => void) | null = null;
  let disposed = false;
  // Where the shell stood when it was last laid, as the log last said it.
  let said: string | null = null;

  /** The shell decided and set, and the fact held with it, in one run; then
   *  the listeners told, each of them reading both as they stand. */
  const lay = () => {
    const view = page?.defaultView;
    if (disposed || !page || !view) return;
    const viewport = { width: view.innerWidth, height: view.innerHeight };
    const box = shellBox(phase, viewport);
    // A launch waits on the shell standing in a settled window's view: each
    // time where it stands changes, or the window settles anew, the log says
    // where, with what it was told.
    const stands = box.kind === "view" ? `the view of the settled window ${box.n}` : "the viewport";
    const saying = `${stands} ${phase?.settled ? phase.n : "unsettled"}`;
    if (saying !== said) {
      said = saying;
      log.info("web:window", `the shell stands in ${stands}: the window ${JSON.stringify(phase)}, the viewport ${JSON.stringify(viewport)}`);
    }
    const root = page.documentElement.style;
    if (box.kind === "view") {
      root.setProperty(SHELL_WIDTH, `${box.width}px`);
      root.setProperty(SHELL_HEIGHT, `${box.height}px`);
      inView = box.n;
    } else {
      root.removeProperty(SHELL_WIDTH);
      root.removeProperty(SHELL_HEIGHT);
      inView = null;
    }
    for (const listener of [...listeners]) listener();
  };

  const heard = (next: WindowPhase) => {
    if (disposed) return;
    phase = next;
    lay();
  };

  return {
    start(next) {
      if (disposed || page !== null) return;
      page = next;
      page.defaultView?.addEventListener("resize", lay);
      // Every launch waits on the phase: the subscription is kept.
      unlisten = keepSubscribed(
        () => doors.subscribe(heard),
        (error) => log.warn("web:window", `subscribing to the window's phase failed: ${String(error)}`),
      );
    },
    inView: () => inView,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    dispose() {
      disposed = true;
      page?.defaultView?.removeEventListener("resize", lay);
      unlisten?.();
      unlisten = null;
      listeners.clear();
    },
  };
}
