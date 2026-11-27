import { describe, expect, it, vi } from "vitest";
import { fresh, heard } from "../../ipc/generated/tasks/feedExamples";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { BoardView, Landed } from "../../presentation/tasks/boardView";
import { createBoardFeed } from "./boardFeed";

// The page's feed, tested on what the boards really publish: the lives the
// tasks crate writes beside the wire types (`feedExamples.ts`).

const WS = "ws-1";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/** A feed subscribed, with the channel its one subscription made. */
function subscribed(open: (ws: string) => Promise<number> = () => Promise.resolve(1)) {
  const channel: { send: ((message: Published) => void) | null } = { send: null };
  const subscribe = vi.fn((onPublished: (message: Published) => void) => {
    channel.send = onPublished;
    return Promise.resolve();
  });
  const opened = vi.fn(open);
  const warn = vi.fn();
  const feed = createBoardFeed({ subscribe, open: opened, warn });
  void feed.start();
  const landed: Landed[] = [];
  feed.listen((one) => landed.push(one));
  const send = (...messages: Published[]) => {
    for (const message of messages) channel.send?.(message);
  };
  return { feed, send, subscribe, opened, warn, landed };
}

/** The view of a channel that heard `messages`. */
function folded(messages: Published[]): BoardView | null {
  const { feed, send } = subscribed();
  send(...messages);
  return feed.view(WS);
}

/** The state a message carries the view to; none for one that carries no
 * view. */
function reaches(message: Published): { life: number; version: number } | null {
  switch (message.kind) {
    case "board":
      return { life: message.life, version: message.version };
    case "delta":
      return { life: message.life, version: message.to };
    default:
      return null;
  }
}

/** What a page subscribing at `(life, version)` holds: the Board it is shown
 * first. */
function shownAt(life: number, version: number): BoardView | null {
  const entry = fresh.find((one) => one.life === life && one.version === version);
  if (!entry) throw new Error(`no board shown at ${life}@${version}`);
  return folded([entry.board]);
}

type DeltaMessage = Extract<Published, { kind: "delta" }>;

const deltas = heard.flatMap((message, at) => (message.kind === "delta" ? [{ at, delta: message as DeltaMessage }] : []));
const goneAt = (life: number) => heard.findIndex((message) => message.kind === "gone" && message.life === life);

describe("the feed's views", () => {
  it("are told every kind of message, a view retiring among them", () => {
    expect(new Set(heard.map((message) => message.kind))).toEqual(new Set(["board", "delta", "withdrawn", "gone"]));
    expect(deltas.some(({ delta }) => delta.retiring)).toBe(true);
    expect(deltas.some(({ delta }) => delta.removed.length > 0)).toBe(true);
  });

  it("are carried by every message to the board a page subscribing then is shown", () => {
    heard.forEach((message, at) => {
      const reached = reaches(message);
      if (reached) expect(folded(heard.slice(0, at + 1)), `${message.kind} ${at}`).toEqual(shownAt(reached.life, reached.version));
    });
  });

  it("let a life go at its Gone, and the next starts from its Board", () => {
    expect(folded(heard.slice(0, goneAt(1) + 1))).toBeNull();
    expect(folded(heard.slice(0, goneAt(1) + 2))?.life).toBe(2);
    expect(folded(heard)).toBeNull();
  });
});

describe("a Delta (a)", () => {
  it("lost leaves the view where it stood, and lets every later Delta of its life go", () => {
    for (const { at, delta } of deltas) {
      const without = [...heard.slice(0, at), ...heard.slice(at + 1, goneAt(delta.life))];
      expect(folded(without), `without ${delta.from}-${delta.to}`).toEqual(shownAt(delta.life, delta.from));
    }
  });

  it("repeated lands once", () => {
    for (const { at, delta } of deltas) {
      const end = goneAt(delta.life);
      const { feed, send, landed } = subscribed();
      send(...heard.slice(0, at + 1), delta, ...heard.slice(at + 1, end));
      const reached = heard.slice(0, end).flatMap((message) => reaches(message) ?? []);
      const last = reached[reached.length - 1];
      expect(feed.view(WS), `${delta.from}-${delta.to} twice`).toEqual(shownAt(last.life, last.version));
      expect(landed.filter((one) => one.kind === "delta" && one.delta === delta)).toHaveLength(1);
    }
  });

  it("out of order lands only where it was counted from", () => {
    for (const [{ at, delta }, next] of deltas.slice(0, -1).map((one, i) => [one, deltas[i + 1]] as const)) {
      if (next.delta.life !== delta.life) continue;
      const swapped = [...heard.slice(0, at), next.delta, delta, ...heard.slice(next.at + 1, goneAt(delta.life))];
      expect(folded(swapped), `${next.delta.from}-${next.delta.to} first`).toEqual(shownAt(delta.life, delta.to));
    }
  });

  it("lands on no view of another life", () => {
    const second = heard.findIndex((message) => message.kind === "board" && message.life === 2 && message.version === 1);
    const ofTheFirst = deltas.find(({ delta }) => delta.life === 1 && delta.from === 1);
    if (!ofTheFirst) throw new Error("the first life's first Delta");
    // Counted from the same version, of the life before.
    expect(folded([heard[second], ofTheFirst.delta])).toEqual(shownAt(2, 1));
  });
});

describe("a Board (c)", () => {
  const firstReady = heard.findIndex((message) => message.kind === "board" && message.life === 1 && message.version === 1);
  const secondReady = heard.findIndex((message) => message.kind === "board" && message.life === 2 && message.version === 1);

  it("of an older life is let go", () => {
    expect(folded([heard[secondReady], heard[firstReady]])).toEqual(shownAt(2, 1));
  });

  it("of the same life replaces the view whatever its version", () => {
    expect(folded([...heard.slice(0, goneAt(1)), heard[firstReady]])).toEqual(shownAt(1, 1));
  });

  it("stands past an older life's Gone", () => {
    expect(folded([heard[secondReady], heard[goneAt(1)]])).toEqual(shownAt(2, 1));
  });
});

describe("changes withdrawn", () => {
  const withdrawn = heard.find((message) => message.kind === "withdrawn");
  if (withdrawn?.kind !== "withdrawn") throw new Error("the lives withdraw a change");

  it("are told once, and change no view", () => {
    const { send, landed } = subscribed();
    send(...heard);
    expect(landed.filter((one) => one.kind === "withdrawn")).toEqual([{ kind: "withdrawn", ws: WS, life: 2, notices: withdrawn.notices }]);
    const before = heard.indexOf(withdrawn);
    expect(folded(heard.slice(0, before + 1))).toEqual(folded(heard.slice(0, before)));
  });

  it("are told of a life the page holds no view of", () => {
    const { send, landed } = subscribed();
    send(withdrawn);
    expect(landed).toEqual([{ kind: "withdrawn", ws: WS, life: 2, notices: withdrawn.notices }]);
  });
});

describe("the subscription (d)", () => {
  it("is made once in the page's life", async () => {
    const { feed, subscribe } = subscribed();
    const again = feed.start();
    await expect(again).resolves.toBeUndefined();
    expect(subscribe).toHaveBeenCalledTimes(1);
  });
});

describe("the store (f)", () => {
  const writable: Published = { kind: "store", store: { kind: "ready", writable: "writable" } };

  it("is read only while the boards are on", () => {
    const { feed, send } = subscribed();
    const told = vi.fn();
    feed.subscribe(told);
    send(writable);
    expect(feed.store()).toBeNull();
    expect(told).not.toHaveBeenCalled();
    feed.switched(true);
    expect(feed.store()).toEqual({ kind: "ready", writable: "writable" });
    send({ kind: "store", store: { kind: "damaged" } });
    expect(feed.store()).toEqual({ kind: "damaged" });
    expect(told).toHaveBeenCalledTimes(2);
    feed.switched(false);
    expect(feed.store()).toBeNull();
  });
});

describe("the boards' switch", () => {
  it("says whether the boards are on — off until first turned on, whatever the store says", () => {
    const { feed, send } = subscribed();
    send({ kind: "store", store: { kind: "ready", writable: "writable" } });
    expect(feed.on()).toBe(false);
    feed.switched(true);
    expect(feed.on()).toBe(true);
    feed.switched(false);
    expect(feed.on()).toBe(false);
  });
});

describe("opening the boards shown", () => {
  it("opens each workspace shown once, while the boards are on and at each turn-on", () => {
    const { feed, opened } = subscribed();
    const release = feed.watch("ws-1");
    feed.watch("ws-1");
    expect(opened).not.toHaveBeenCalled();
    feed.switched(true);
    feed.watch("ws-2");
    const third = feed.watch("ws-1");
    expect(opened.mock.calls).toEqual([["ws-1"], ["ws-2"]]);
    release();
    release();
    third();
    feed.switched(false);
    feed.switched(true);
    expect(opened.mock.calls.slice(2)).toEqual([["ws-1"], ["ws-2"]]);
  });

  it("lets a workspace no surface shows go unopened", () => {
    const { feed, opened } = subscribed();
    feed.watch("ws-1")();
    feed.switched(true);
    expect(opened).not.toHaveBeenCalled();
  });

  it("says why a board did not open, until a Board of it comes", async () => {
    const { feed, send } = subscribed(() => Promise.reject({ kind: "off" }));
    feed.watch(WS);
    feed.switched(true);
    await settle();
    expect(feed.refused(WS)).toEqual({ kind: "off" });
    send(heard[0]);
    expect(feed.refused(WS)).toBeNull();
  });

  it("logs a throw that is no code, and holds no refusal for it", async () => {
    const { feed, warn } = subscribed(() => Promise.reject(new Error("the bridge is down")));
    feed.watch(WS);
    feed.switched(true);
    await settle();
    expect(feed.refused(WS)).toBeNull();
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("the bridge is down"));
  });

  it("heeds only the last open made for a workspace", async () => {
    const answers: { resolve: (life: number) => void; reject: (error: unknown) => void }[] = [];
    const { feed } = subscribed(() => new Promise<number>((resolve, reject) => answers.push({ resolve, reject })));
    feed.watch(WS);
    feed.switched(true);
    feed.switched(false);
    feed.switched(true);
    answers[1].resolve(2);
    answers[0].reject({ kind: "off" });
    await settle();
    expect(feed.refused(WS)).toBeNull();
    // And the other way round: the last refused, an earlier one opened.
    feed.switched(false);
    feed.switched(true);
    feed.switched(false);
    feed.switched(true);
    answers[3].reject({ kind: "unpublished" });
    answers[2].resolve(3);
    await settle();
    expect(feed.refused(WS)).toEqual({ kind: "unpublished" });
  });

  it("makes no view of an open's answer (g)", async () => {
    let answer: (life: number) => void = () => {};
    const { feed, send } = subscribed(() => new Promise<number>((resolve) => (answer = resolve)));
    feed.watch(WS);
    feed.switched(true);
    send(...heard.slice(0, goneAt(1) + 1));
    answer(1);
    await settle();
    expect(feed.view(WS)).toBeNull();
  });
});
