/**
 * The page's half of the arrangement's machine: what only the page knows,
 * fed to it, and the machine's snapshot, heard.
 *
 * The stage's chrome — its gap and padding, a pane's header and border, the
 * tray's row, the dock's column, the strip's column and the deck's bar — is
 * the cascade's: the numbers stay in the
 * CSS, and the page measures them once per life and feeds them to the
 * machine, which lays every frame from them. Whether the machine took this
 * page's chrome is its own word: the number the door answered the chrome
 * with, reached by the snapshot's `seen`.
 */
import type { arrangementFeed, arrangementSubscribe } from "../ipc/arrangement";
import type { Chrome } from "../ipc/generated/arrangement/Chrome";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import { log } from "../ipc/log";
import { keepSubscribed } from "./keptSubscription";

/** How long a feed that failed waits before it is sent again. */
export const FEED_RETRY_MS = 1_000;

/** The arrangement's doors the feed speaks through. */
export interface ArrangementDoors {
  feed: typeof arrangementFeed;
  subscribe: typeof arrangementSubscribe;
}

export interface ArrangementFeed {
  /** Listen to the machine's snapshots, from now on; a subscription that
   *  fails is made again. */
  start(): void;
  /** Feed the machine this page's chrome; a feed that fails is sent again.
   *  None — the page's chrome did not read — leaves nothing to wait for:
   *  the gate opens, and the frame door answers from what the machine
   *  holds. */
  chrome(chrome: Chrome | null): void;
  /** Settles once a snapshot says the machine took this page's chrome:
   *  `seen` at or past the number the door answered it with — or once the
   *  page had none to feed. */
  taken(): Promise<void>;
  /** Be told of each snapshot heard. */
  subscribe(listener: () => void): () => void;
  dispose(): void;
}

export function createArrangementFeed(doors: ArrangementDoors): ArrangementFeed {
  /** The number the door answered this page's chrome with, once it has. */
  let fed: number | null = null;
  /** The `seen` of the newest snapshot heard. */
  let seen: number | null = null;
  const listeners = new Set<() => void>();
  let open: () => void = () => {};
  const taken = new Promise<void>((resolve) => {
    open = resolve;
  });
  let retry: ReturnType<typeof setTimeout> | null = null;
  let unlisten: (() => void) | null = null;
  let started = false;
  let disposed = false;

  /** The gate: the machine took the chrome once it has seen its number. */
  const settle = () => {
    if (fed !== null && seen !== null && seen >= fed) open();
  };

  const heard = (snapshot: Snapshot) => {
    if (disposed) return;
    seen = snapshot.seen;
    settle();
    for (const listener of [...listeners]) listener();
  };

  const send = (chrome: Chrome) => {
    if (disposed) return;
    void doors.feed({ kind: "chrome", chrome }).then((answer) => {
      if (disposed) return;
      if (answer.kind === "answered" && answer.fed.kind === "numbered") {
        fed = answer.fed.n;
        settle();
        return;
      }
      log.warn("web:arrangement", "feeding the chrome got no number");
      if (retry !== null) return;
      retry = setTimeout(() => {
        retry = null;
        send(chrome);
      }, FEED_RETRY_MS);
    });
  };

  return {
    start() {
      if (started || disposed) return;
      started = true;
      // The gate opens on what the snapshot says, so the subscription is
      // kept: one that failed is made again, as a feed that failed is sent
      // again.
      unlisten = keepSubscribed(
        () => doors.subscribe(heard),
        (error) => log.warn("web:arrangement", `subscribing to the snapshot failed: ${String(error)}`),
      );
    },
    chrome(chrome) {
      if (chrome !== null) send(chrome);
      else if (!disposed) open();
    },
    taken: () => taken,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    dispose() {
      disposed = true;
      if (retry !== null) clearTimeout(retry);
      retry = null;
      unlisten?.();
      unlisten = null;
      listeners.clear();
    },
  };
}

/** A length the cascade resolved — `6px`, or a bare `0` — one length,
 *  whole; null for anything else. */
function length(value: string): number | null {
  const match = /^(?:(\d+(?:\.\d+)?)px|0)$/.exec(value.trim());
  return match ? Number(match[1] ?? 0) : null;
}

/**
 * The stage's chrome as the cascade of `doc` holds it, or null — the field
 * that was not read named in the log — when a number does not read.
 *
 * Measured on a probe of its own, built with the real classes, read and
 * taken down at once: the tray and the dock need not be on screen for their
 * numbers to be the stage's.
 * - `gap` and `padding` — the grid's (`.deck__grid`);
 * - `border` — a pane's top border (`.pane`); `header` — its bar's height
 *   (`.pane__bar`);
 * - `trayRow` — the tray's top padding, a chip's height and the tray's
 *   bottom padding (`.deck__tray`, `.minimized--chip`);
 * - `dock` — the dock's width and its left border (`.dock`);
 * - `strip` — the strip's width (`.strip`); `bar` — the deck's bar's height
 *   (`.deck__bar`): what the window gives up beside and above the stage.
 */
export function probeChrome(doc: Document): Chrome | null {
  const box = (tag: string, className: string, ...children: HTMLElement[]) => {
    const element = doc.createElement(tag);
    element.className = className;
    element.append(...children);
    return element;
  };
  const grid = box("div", "deck__grid");
  const bar = box("header", "pane__bar");
  const pane = box("section", "pane", bar);
  const chip = box("button", "minimized minimized--chip");
  const tray = box("div", "deck__tray", box("div", "deck__tray-items", chip));
  const dock = box("aside", "dock");
  const strip = box("nav", "strip");
  const deckBar = box("header", "deck__bar");
  const probe = box("div", "", grid, pane, tray, dock, strip, deckBar);
  probe.setAttribute("aria-hidden", "true");
  probe.style.position = "absolute";
  probe.style.visibility = "hidden";
  probe.style.pointerEvents = "none";
  doc.body.append(probe);
  try {
    const view = doc.defaultView;
    const [gridStyle, paneStyle, barStyle, trayStyle, chipStyle, dockStyle, stripStyle, deckBarStyle] = [
      grid,
      pane,
      bar,
      tray,
      chip,
      dock,
      strip,
      deckBar,
    ].map((element) => view?.getComputedStyle(element));
    const unread: string[] = [];
    /** The sum of `lengths`, as `field` reads; a part that does not read
     *  leaves the field unread. */
    const read = (field: string, ...lengths: (string | undefined)[]): number => {
      const parts = lengths.map((value) => length(value ?? ""));
      if (parts.some((part) => part === null)) unread.push(field);
      return parts.reduce<number>((sum, part) => sum + (part ?? 0), 0);
    };
    const chrome: Chrome = {
      gap: read("gap", gridStyle?.gap),
      padding: {
        top: read("padding.top", gridStyle?.paddingTop),
        right: read("padding.right", gridStyle?.paddingRight),
        bottom: read("padding.bottom", gridStyle?.paddingBottom),
        left: read("padding.left", gridStyle?.paddingLeft),
      },
      header: read("header", barStyle?.height),
      border: read("border", paneStyle?.borderTopWidth),
      trayRow: read("trayRow", trayStyle?.paddingTop, chipStyle?.height, trayStyle?.paddingBottom),
      dock: read("dock", dockStyle?.width, dockStyle?.borderLeftWidth),
      strip: read("strip", stripStyle?.width),
      bar: read("bar", deckBarStyle?.height),
    };
    if (unread.length === 0) return chrome;
    log.warn("web:arrangement", `chrome unread: ${unread.join(", ")}`);
    return null;
  } finally {
    probe.remove();
  }
}
