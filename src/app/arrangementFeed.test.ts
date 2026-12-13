import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { arrangementFeed, arrangementSubscribe, FeedAnswer } from "../ipc/arrangement";
import type { Chrome } from "../ipc/generated/arrangement/Chrome";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import { log } from "../ipc/log";
import { styledDocument } from "../styles/testSupport";
import { createArrangementFeed, FEED_RETRY_MS, probeChrome } from "./arrangementFeed";
import { RESUBSCRIBE_MS } from "./keptSubscription";

/** The chrome the stage of step 0 was laid in — its fixture's, which the
 *  arrangement crate holds its frames to. */
const fixture = join(__dirname, "../../crates/arrangement/impl/src/domain/frame/parity.json");
function fixtureChrome(): unknown {
  const parsed: unknown = JSON.parse(readFileSync(fixture, "utf8"));
  return typeof parsed === "object" && parsed !== null ? Reflect.get(parsed, "chrome") : null;
}

const CHROME: Chrome = {
  gap: 6,
  padding: { top: 0, right: 6, bottom: 6, left: 6 },
  header: 28,
  border: 1,
  trayRow: 30,
  dock: 341,
  strip: 58,
  bar: 30,
};

/** Settles the promises queued so far. */
const flush = () => vi.advanceTimersByTimeAsync(0);

/** The feed door's answer to a message it numbered `n`. */
function numbered(n: number): FeedAnswer {
  return { kind: "answered", fed: { kind: "numbered", n } };
}

/** No answer from the feed door. */
const UNREACHABLE: FeedAnswer = { kind: "fault", fault: { kind: "unreachable" } };

/** The doors as the feed holds them, and the snapshot channel it opened. */
function doors(feed: typeof arrangementFeed) {
  let onSnapshot: ((snapshot: Snapshot) => void) | null = null;
  const subscribe = vi.fn<typeof arrangementSubscribe>(async (listener) => {
    onSnapshot = listener;
  });
  return {
    doors: { feed: vi.fn(feed), subscribe },
    hear(seen: number) {
      if (onSnapshot === null) throw new Error("nothing subscribed to the snapshot");
      onSnapshot({ seen, read: true, teams: [] });
    },
  };
}

/** Whether `promise` has settled, as of now. */
function settled(promise: Promise<void>): () => boolean {
  let done = false;
  void promise.then(() => {
    done = true;
  });
  return () => done;
}

describe("probeChrome", () => {
  it("reads the stage's chrome off the app's styles: the fixture's grid and tray row, a pane's header and border, the dock, the strip and the deck's bar", () => {
    const chrome = probeChrome(styledDocument());
    expect(chrome).toEqual(CHROME);
    expect({ gap: chrome?.gap, padding: chrome?.padding, trayRow: chrome?.trayRow }).toEqual(fixtureChrome());
  });

  it("takes its probe down once read", () => {
    const doc = styledDocument();
    const before = doc.body.innerHTML;
    probeChrome(doc);
    expect(doc.body.innerHTML).toBe(before);
  });

  it("reads the strip's width and the deck's bar's height, what the reference window gives up around the stage", () => {
    const doc = styledDocument();
    for (const sheet of doc.querySelectorAll("style")) {
      sheet.textContent = (sheet.textContent ?? "")
        .replace(/^(\.strip \{[^}]*?)width: 58px;/m, "$1width: 64px;")
        .replace(/^(\.deck__bar \{[^}]*?)height: 30px;/m, "$1height: 36px;");
    }
    expect(probeChrome(doc)).toEqual({ ...CHROME, strip: 64, bar: 36 });
  });

  it("reads nothing, and names what it could not read, when a class it needs is not in the cascade", () => {
    const warn = vi.spyOn(log, "warn");
    const doc = styledDocument();
    for (const sheet of doc.querySelectorAll("style")) {
      sheet.textContent = (sheet.textContent ?? "").replace(/^\.dock \{/m, ".dock-gone {");
    }
    expect(probeChrome(doc)).toBeNull();
    expect(warn).toHaveBeenCalledWith("web:arrangement", "chrome unread: dock");
    warn.mockRestore();
  });
});

describe("createArrangementFeed", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("opens taken() only on a snapshot that has seen the number the chrome was answered with", async () => {
    const machine = doors(async () => numbered(3));
    const feed = createArrangementFeed(machine.doors);
    const heard = vi.fn();
    feed.subscribe(heard);
    feed.start();
    const taken = settled(feed.taken());
    feed.chrome(CHROME);
    await flush();
    expect(machine.doors.feed).toHaveBeenCalledWith({ kind: "chrome", chrome: CHROME });

    machine.hear(2);
    await flush();
    expect(taken(), "a snapshot short of the chrome's number").toBe(false);

    machine.hear(3);
    await flush();
    expect(taken()).toBe(true);
    expect(heard).toHaveBeenCalledTimes(2);
    feed.dispose();
  });

  it("opens taken() when the snapshot that has seen the chrome came before the door's answer", async () => {
    let answer: (answer: FeedAnswer) => void = () => {};
    const machine = doors(() => new Promise<FeedAnswer>((resolve) => (answer = resolve)));
    const feed = createArrangementFeed(machine.doors);
    feed.start();
    const taken = settled(feed.taken());
    feed.chrome(CHROME);
    await flush();
    machine.hear(4);
    await flush();
    expect(taken(), "no number to have seen yet").toBe(false);

    answer(numbered(4));
    await flush();
    expect(taken()).toBe(true);
    feed.dispose();
  });

  it("sends the chrome again a second after a feed that got no answer, and holds the number of the one that got through", async () => {
    const warn = vi.spyOn(log, "warn");
    const feeds = vi.fn<typeof arrangementFeed>().mockResolvedValueOnce(UNREACHABLE).mockResolvedValue(numbered(7));
    const machine = doors(feeds);
    const feed = createArrangementFeed(machine.doors);
    feed.start();
    const taken = settled(feed.taken());
    feed.chrome(CHROME);
    await flush();
    expect(machine.doors.feed).toHaveBeenCalledTimes(1);
    expect(warn).toHaveBeenCalledWith("web:arrangement", "feeding the chrome got no number");

    // A second: not a millisecond sooner.
    await vi.advanceTimersByTimeAsync(999);
    expect(machine.doors.feed).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(machine.doors.feed).toHaveBeenCalledTimes(2);
    expect(machine.doors.feed).toHaveBeenLastCalledWith({ kind: "chrome", chrome: CHROME });

    machine.hear(6);
    await flush();
    expect(taken()).toBe(false);
    machine.hear(7);
    await flush();
    expect(taken()).toBe(true);
    feed.dispose();
    warn.mockRestore();
  });

  it("subscribes again a second after a subscription that failed, and opens taken() on what the new one hears", async () => {
    const warn = vi.spyOn(log, "warn");
    const machine = doors(async () => numbered(3));
    machine.doors.subscribe.mockRejectedValueOnce(new Error("no app"));
    const feed = createArrangementFeed(machine.doors);
    feed.start();
    const taken = settled(feed.taken());
    feed.chrome(CHROME);
    await flush();
    expect(machine.doors.subscribe).toHaveBeenCalledTimes(1);
    expect(warn).toHaveBeenCalledWith("web:arrangement", expect.stringContaining("no app"));

    // A second: not a millisecond sooner.
    await vi.advanceTimersByTimeAsync(999);
    expect(machine.doors.subscribe).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(machine.doors.subscribe).toHaveBeenCalledTimes(2);

    machine.hear(3);
    await flush();
    expect(taken()).toBe(true);
    feed.dispose();
    warn.mockRestore();
  });

  it("opens taken() at once on a page whose chrome did not read, feeding nothing: there is nothing to wait for", async () => {
    const machine = doors(async () => numbered(3));
    const feed = createArrangementFeed(machine.doors);
    feed.start();
    const taken = settled(feed.taken());
    feed.chrome(null);
    await flush();
    expect(taken()).toBe(true);
    expect(machine.doors.feed).not.toHaveBeenCalled();
    feed.dispose();
  });

  it("sends nothing more once disposed", async () => {
    const feeds = vi.fn<typeof arrangementFeed>().mockResolvedValue(UNREACHABLE);
    const machine = doors(feeds);
    const feed = createArrangementFeed(machine.doors);
    feed.start();
    feed.chrome(CHROME);
    await flush();
    feed.dispose();
    await vi.advanceTimersByTimeAsync(FEED_RETRY_MS * 3);
    expect(machine.doors.feed).toHaveBeenCalledTimes(1);
  });

  it("subscribes no more once disposed", async () => {
    const machine = doors(async () => numbered(3));
    machine.doors.subscribe.mockRejectedValue(new Error("no app"));
    const feed = createArrangementFeed(machine.doors);
    feed.start();
    await flush();
    feed.dispose();
    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS * 3);
    expect(machine.doors.subscribe).toHaveBeenCalledTimes(1);
  });
});
