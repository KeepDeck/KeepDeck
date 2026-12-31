/**
 * The page's half of the arrangement's machine: what only the page knows,
 * fed to it, and the machine's snapshot, heard.
 *
 * - The stage's chrome — its gap and padding, a pane's header and border,
 *   the tray's row, the strip's column and the deck's
 *   bar — is the cascade's: the numbers stay in the CSS, and the page
 *   measures them once per life and feeds them to the machine, which lays
 *   every frame from them.
 * - The deck's members: every team of the deck, its members in the deck's
 *   order, each with its seat, told once the runtime has them — the deck
 *   loaded, and the window's terminals claimed, so the display told the
 *   machine its cell before any member — and then each team again whenever
 *   its members part from those told last (`stage/rosterSends.ts`).
 * - A fork's arrival — right after its source — told before the deck that
 *   seats it is written, and answered once it is on disk, or at once with
 *   why not.
 *
 * Every message goes down one chain, the next only once the door answered
 * the last: the door takes each on a task of its own, so two in flight
 * could reach the machine in either order. A message the door gave no
 * number is sent again a second later, and nothing after it goes before it
 * does. Whether the machine took what the page sent is its own word: the
 * number the door answered a message with, reached by the snapshot's
 * `seen`.
 */
import type { DeckLoad } from "../domain/lifecycle";
import type { arrangementFeed, arrangementSubscribe, FeedFault } from "../ipc/arrangement";
import type { Arrival } from "../ipc/generated/arrangement/Arrival";
import type { Chrome } from "../ipc/generated/arrangement/Chrome";
import type { Feed } from "../ipc/generated/arrangement/Feed";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import { log } from "../ipc/log";
import { rosterSends, rostersOf } from "../presentation/stage/rosterSends";
import type { DeckWatch } from "./deckStore";
import { keepSubscribed } from "./keptSubscription";

/** How long a feed that failed waits before it is sent again. */
export const FEED_RETRY_MS = 1_000;

/** The arrangement's doors the feed speaks through. */
export interface ArrangementDoors {
  feed: typeof arrangementFeed;
  subscribe: typeof arrangementSubscribe;
}

export interface ArrangementFeedDeps extends ArrangementDoors {
  /** The deck whose members the machine is told. */
  deck: DeckWatch;
}

/** A fork seated right after its source: `pane`, on `team`, after `after`. */
export type ForkArrival = Omit<Extract<Feed, { kind: "arrived" }>, "kind">;

/** How a fork's arrival went, as the machine answered it — or why no
 *  answer came: none from the door, or the chain was waiting to send a
 *  message again. */
export type ArrivedAnswer = { kind: "answered"; arrival: Arrival } | { kind: "fault"; fault: FeedFault };

export interface ArrangementFeed {
  /** Listen to the machine's snapshots, from now on; a subscription that
   *  fails is made again. */
  start(): void;
  /** Feed the machine this page's chrome. None — the page's chrome did not
   *  read — feeds nothing, and the frame door answers from what the machine
   *  holds. */
  chrome(chrome: Chrome | null): void;
  /** Tell the machine the deck's members, once: every team as the deck
   *  stands, with how it `loaded`, and from then on each team whose members
   *  part from those told last, on each change of the deck. */
  members(loaded: DeckLoad): void;
  /** Tell the machine of a fork's arrival, after the deck's members: how it
   *  went once the machine answered. A chain waiting to send a message
   *  again — now, or while the arrival waits in it — answers at once that
   *  no answer came: the deck's writes do not wait on a door that gives
   *  none. */
  arrived(arrival: ForkArrival): Promise<ArrivedAnswer>;
  /** The gate: settles once a snapshot says the stage can open and
   *  took everything the page sent, from the deck's members on, as of this
   *  call — `seen` at or past the number the door answered the last message
   *  with; the deck's members, while they are not sent yet. */
  taken(): Promise<void>;
  /** Each snapshot heard. When the machine leaves its temporary grid, its
   *  publication version is the minimum for subsequent frames. */
  subscribe(listener: (restoredAt?: number) => void): () => void;
  /** The last snapshot heard — the same object until another is heard;
   *  null before the first. */
  snapshot(): Snapshot | null;
  dispose(): void;
}

/** A message the door numbers, and its number once it answered. */
interface Numbered {
  kind: "numbered";
  message: Feed;
  n: number | null;
}

/** A fork's arrival, and whoever waits for its answer. */
interface Arriving {
  kind: "arriving";
  message: Feed;
  answer(answer: ArrivedAnswer): void;
}

/** No answer to an arrival. */
const UNANSWERED: ArrivedAnswer = { kind: "fault", fault: { kind: "unreachable" } };

export function createArrangementFeed(deps: ArrangementFeedDeps): ArrangementFeed {
  /** What is sent and not answered yet, in the order sent: the head on its
   *  way to the door. */
  let chain: (Numbered | Arriving)[] = [];
  let sending = false;
  /** The chain waits to send again a message the door gave no number. */
  let retrying = false;
  /** The newest numbered message sent from the deck's members on; none
   *  before them. */
  let last: Numbered | null = null;
  /** The newest snapshot heard. */
  let heardLast: Snapshot | null = null;
  /** The gates waiting, each for the message it waits for the machine to
   *  have taken — none: the deck's members, not sent yet. */
  const gates = new Set<{ upTo: Numbered | null; open: () => void }>();
  let membersSent = false;
  let afterMembers: () => void = () => {};
  const members = new Promise<void>((resolve) => {
    afterMembers = resolve;
  });
  const listeners = new Set<(restoredAt?: number) => void>();
  let retry: ReturnType<typeof setTimeout> | null = null;
  let wake: (() => void) | null = null;
  let unlisten: (() => void) | null = null;
  let stopDeck: (() => void) | null = null;
  let started = false;
  let disposed = false;

  /** Whether the machine took `message`: the stage can open, and its
   *  snapshot has seen the number the door answered `message` with. */
  const took = (message: Numbered | null) =>
    message !== null && message.n !== null && heardLast !== null && heardLast.read && heardLast.seen >= message.n;

  const settle = () => {
    for (const gate of [...gates]) {
      if (!took(gate.upTo)) continue;
      gates.delete(gate);
      gate.open();
    }
  };

  const heard = (snapshot: Snapshot) => {
    if (disposed) return;
    const leftTemporaryGrid = heardLast?.storage?.kind === "retryingRead" && snapshot.storage?.kind !== "retryingRead";
    heardLast = snapshot;
    settle();
    for (const listener of [...listeners]) listener(leftTemporaryGrid ? snapshot.version : undefined);
  };

  /** A second, or until the feed goes. */
  const pause = () =>
    new Promise<void>((resolve) => {
      wake = resolve;
      retry = setTimeout(() => {
        retry = null;
        wake = null;
        resolve();
      }, FEED_RETRY_MS);
    });

  /** Answer every arrival waiting in the chain that no answer came, and
   *  take them out of it. */
  const unanswer = () => {
    for (const queued of chain) if (queued.kind === "arriving") queued.answer(UNANSWERED);
    chain = chain.filter((queued) => queued.kind === "numbered");
  };

  /** Send the chain's head, then the next once it is answered, until the
   *  chain is empty. */
  const pump = async () => {
    if (sending) return;
    sending = true;
    while (!disposed && chain.length > 0) {
      const head = chain[0];
      const answer = await deps.feed(head.message);
      if (disposed) break;
      if (head.kind === "arriving") {
        chain.shift();
        head.answer(answer.kind === "answered" && answer.fed.kind === "arrived" ? { kind: "answered", arrival: answer.fed.arrival } : UNANSWERED);
        continue;
      }
      if (answer.kind === "answered" && answer.fed.kind === "numbered") {
        chain.shift();
        head.n = answer.fed.n;
        retrying = false;
        settle();
        continue;
      }
      log.warn("web:arrangement", `feeding the ${head.message.kind} got no number`);
      retrying = true;
      unanswer();
      await pause();
    }
    sending = false;
  };

  /** Put `message` on the chain, to be numbered. */
  const send = (message: Feed): Numbered => {
    const numbered: Numbered = { kind: "numbered", message, n: null };
    chain.push(numbered);
    void pump();
    return numbered;
  };

  return {
    start() {
      if (started || disposed) return;
      started = true;
      // The gate opens on what the snapshot says, so the subscription is
      // kept: one that failed is made again, as a feed that failed is sent
      // again.
      unlisten = keepSubscribed(
        () => deps.subscribe(heard),
        (error) => log.warn("web:arrangement", `subscribing to the snapshot failed: ${String(error)}`),
      );
    },
    chrome(chrome) {
      if (chrome !== null && !disposed) send({ kind: "chrome", chrome });
    },
    members(loaded) {
      if (membersSent || disposed) return;
      membersSent = true;
      let { workspaces } = deps.deck.getSnapshot();
      let sent = rostersOf({ workspaces });
      const deck = send({ kind: "deck", loaded, rosters: sent });
      last = deck;
      for (const gate of gates) gate.upTo ??= deck;
      stopDeck = deps.deck.subscribe(() => {
        const next = deps.deck.getSnapshot().workspaces;
        // Every roster input lives in workspaces. View changes retain that array.
        if (next === workspaces) return;
        workspaces = next;
        const rosters = rostersOf({ workspaces });
        for (const roster of rosterSends(rosters, sent)) last = send({ kind: "roster", ...roster });
        sent = rosters;
      });
      afterMembers();
    },
    async arrived(arrival) {
      await members;
      if (disposed || retrying) return UNANSWERED;
      return new Promise<ArrivedAnswer>((answer) => {
        chain.push({ kind: "arriving", message: { kind: "arrived", ...arrival }, answer });
        void pump();
      });
    },
    taken() {
      return new Promise<void>((open) => {
        gates.add({ upTo: last, open });
        settle();
      });
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    snapshot: () => heardLast,
    dispose() {
      disposed = true;
      if (retry !== null) clearTimeout(retry);
      retry = null;
      wake?.();
      wake = null;
      unanswer();
      chain = [];
      stopDeck?.();
      stopDeck = null;
      afterMembers();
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
 * taken down at once, even when the tray is off screen.
 * - `gap` and `padding` — the grid's (`.deck__grid`);
 * - `border` — a pane's top border (`.pane`); `header` — its bar's height
 *   (`.pane__bar`);
 * - `trayRow` — the tray's top padding, a chip's height and the tray's
 *   bottom padding (`.deck__tray`, `.minimized--chip`);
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
  const strip = box("nav", "strip");
  const deckBar = box("header", "deck__bar");
  const probe = box("div", "", grid, pane, tray, strip, deckBar);
  probe.setAttribute("aria-hidden", "true");
  probe.style.position = "absolute";
  probe.style.visibility = "hidden";
  probe.style.pointerEvents = "none";
  doc.body.append(probe);
  try {
    const view = doc.defaultView;
    const [gridStyle, paneStyle, barStyle, trayStyle, chipStyle, stripStyle, deckBarStyle] = [
      grid,
      pane,
      bar,
      tray,
      chip,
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
