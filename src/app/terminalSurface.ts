import { errorMessage } from "@keepdeck/plugin-api";
import { TERMINAL_THEME } from "@keepdeck/terminal-kit";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { MarkerFormat } from "../ipc/generated/terminal/MarkerFormat";
import type { TerminalFact } from "../ipc/generated/terminal/TerminalFact";
import type { ViewId } from "../ipc/generated/terminal/ViewId";
import { log } from "../ipc/log";
import { claimTerminals, layoutTerminals } from "../ipc/terminal";
import { heard, NO_FACTS, resizesHoles, rootSurface, type SurfaceFacts } from "../presentation/terminal/surfaceFacts";
import { layoutOf, markerTransform, type MeasuredHole } from "../presentation/terminal/surfaceLayout";
import { TERMINAL_TEXT, terminalTheme } from "../presentation/terminal/terminalTheme";

/** The page's half of the window's terminals: the holes they show through,
 * and what they tell the page. */
export interface TerminalSurface {
  /** Show `session`'s terminal through `element`, as a view of its own,
   * measured every frame something may have moved it — until the answer
   * is called. */
  hole(element: HTMLElement, session: SessionId): () => void;
  /** What the window's terminals told this page life, as it stands. */
  facts: { subscribe(listener: () => void): () => void; snapshot(): SurfaceFacts };
}

/** The root's attribute that says how the page sits over the display
 * (terminal.css paints the chain to the holes by it). */
const ROOT_SURFACE = "data-terminals";

/** What a claim answered: the epoch marker, in its format, on the page. */
interface Claimed {
  format: MarkerFormat;
  marker: HTMLElement;
}

/**
 * Start this page life's surface — once, at the page's start: claim the
 * window's terminals in the page's theme and text, and from the answer on
 * keep the display placing each view under its hole. Whatever may have
 * moved a hole (a hole registered or let go, a hole resized, the window
 * resized, the screen's resolution, anything on the page that changed, a
 * fact that resizes holes) asks for one frame. That frame measures every
 * hole, and when the layout differs from the last one sent — the first
 * always does, so the display's start check has a layout to wait on — it
 * is a new epoch: the marker moved to it, and the layout sent unawaited, in
 * the same frame, so the display places it in the commit that shows the
 * marker there.
 */
export function startTerminalSurface(): TerminalSurface {
  const holes = new Map<ViewId, { element: HTMLElement; session: SessionId }>();
  const listeners = new Set<() => void>();
  let facts = NO_FACTS;
  let claimed: Claimed | null = null;
  let nextView: ViewId = 1;
  let epoch = 0;
  let sent: string | null = null;
  let requested = false;

  function request(): void {
    if (claimed === null || requested) return;
    requested = true;
    requestAnimationFrame(frame);
  }

  function frame(): void {
    requested = false;
    if (claimed === null) return;
    const measured: MeasuredHole[] = Array.from(holes, ([view, { element, session }]) => {
      const box = element.getBoundingClientRect();
      const rect = { x: box.x, y: box.y, width: box.width, height: box.height };
      return { view, session, rect, visibility: getComputedStyle(element).visibility };
    });
    const layout = layoutOf(measured, facts);
    if (layout.key === sent) return;
    sent = layout.key;
    epoch += 1;
    claimed.marker.style.transform = markerTransform(epoch, claimed.format);
    layoutTerminals({ epoch, shown: layout.shown, ghost: null, blur: 0 }, layout.terminals).catch((thrown: unknown) => log.warn("web:terminal", `layout: ${errorMessage(thrown)}`));
  }

  function hear(fact: TerminalFact): void {
    facts = heard(facts, fact);
    const root = rootSurface(facts);
    if (root === null) document.documentElement.removeAttribute(ROOT_SURFACE);
    else document.documentElement.setAttribute(ROOT_SURFACE, root);
    for (const listener of listeners) listener();
    if (resizesHoles(fact)) request();
  }

  async function claim(): Promise<void> {
    const answer = await claimTerminals(terminalTheme(TERMINAL_THEME), TERMINAL_TEXT, hear);
    if (answer.kind === "refused") {
      log.warn("web:terminal", `unclaimed: ${answer.code}`);
      return;
    }
    const marker = document.createElement("div");
    marker.className = "terminal-marker";
    marker.style.width = `${answer.marker.width}px`;
    marker.style.height = `${answer.marker.height}px`;
    document.body.append(marker);
    claimed = { format: answer.marker, marker };
    request();
  }

  const resized = new ResizeObserver(request);
  new MutationObserver((records) => {
    if (records.some((record) => record.target !== claimed?.marker)) request();
  }).observe(document.body, { subtree: true, childList: true, attributes: true });
  window.addEventListener("resize", request);
  // The ratio only arms the query: what a hole holds in cells is sized by
  // the display's own Scale fact.
  const watchResolution = (): void => {
    matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener(
      "change",
      () => {
        request();
        watchResolution();
      },
      { once: true },
    );
  };
  watchResolution();
  void claim().catch((thrown: unknown) => log.warn("web:terminal", `claim: ${errorMessage(thrown)}`));

  return {
    hole(element, session) {
      const view = nextView++;
      holes.set(view, { element, session });
      resized.observe(element);
      request();
      return () => {
        if (!holes.delete(view)) return;
        resized.unobserve(element);
        request();
      };
    },
    facts: {
      subscribe(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      snapshot: () => facts,
    },
  };
}
