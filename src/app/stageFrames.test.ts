import { afterEach, describe, expect, it, vi } from "vitest";
import { deckReducer, type DeckAction, type DeckState, type Project } from "../domain/deck";
import { deckState, teamedProject } from "../domain/deck/reducer.testSupport";
import type { arrangementFrame, FeedAnswer } from "../ipc/arrangement";
import type { Chrome } from "../ipc/generated/arrangement/Chrome";
import type { Feed } from "../ipc/generated/arrangement/Feed";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import { log } from "../ipc/log";
import { askOf } from "../presentation/stage/frameKey";
import { createArrangementFeed } from "./arrangementFeed";
import { createDeckStore } from "./deckStore";
import { createDeckWrites } from "./deckWrites";
import { createStageFrames, type Prepared } from "./stageFrames";
import { frameDoor, shownFrame } from "./stageFrames.test-support";

const CHROME: Chrome = {
  gap: 6,
  padding: { top: 0, right: 6, bottom: 6, left: 6 },
  header: 28,
  border: 1,
  trayRow: 30,
  strip: 58,
  bar: 30,
};

/** The number the feed door answers each message of this page with. */
const HANDSHAKE = 5;

/** The feed door's answer to a message it numbered `n`. */
function fedAs(n: number): FeedAnswer {
  return { kind: "answered", fed: { kind: "numbered", n } };
}

const archived = (project: Project): Project => ({ ...project, archived: { at: "2026-01-01T00:00:00Z", phase: "archived" } });

/** Four projects: two with a team open, one at the cards level, and one
 * archived with its team open — the stage mounts the first three. */
const DECK = deckState({
  projects: [
    teamedProject("ws-1", ["pane-1", "pane-2"], "team-1"),
    teamedProject("ws-2", ["pane-3"], "team-2"),
    teamedProject("ws-3", ["pane-4"], "team-3"),
    archived(teamedProject("ws-4", ["pane-5"], "team-4")),
  ],
  activeId: "ws-1",
  viewByProject: { "ws-1": { teamOpen: "team-1" }, "ws-2": { teamOpen: "team-2" }, "ws-4": { teamOpen: "team-4" } },
});

/** One project, its team of two open. */
const ONE = deckState({
  projects: [teamedProject("ws-1", ["pane-1", "pane-2"], "team-1")],
  activeId: "ws-1",
  viewByProject: { "ws-1": { teamOpen: "team-1" } },
});

const MINIMIZE_2: DeckAction = { type: "toggleMinimize", projectId: "ws-1", paneId: "pane-2" };

const after = (state: DeckState, ...actions: DeckAction[]) => actions.reduce(deckReducer, state);

const projectIn = (state: DeckState, projectId: string): Project => {
  const project = state.projects.find((candidate) => candidate.id === projectId);
  if (project === undefined) throw new Error(`no ${projectId} on the deck`);
  return project;
};

/** The ask of `projectId`'s open team in `state`. */
const askIn = (state: DeckState, projectId: string): FrameAsk => {
  const ask = askOf(projectIn(state, projectId), state.viewByProject[projectId]);
  if (ask === null) throw new Error(`no team open on ${projectId}`);
  return ask;
};

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** What `promise` settled to by now — undefined while it has not. */
function settled<T>(promise: Promise<T>): () => T | undefined {
  let value: T | undefined;
  void promise.then((given) => {
    value = given;
  });
  return () => value;
}

const disposals: (() => void)[] = [];
afterEach(() => {
  for (const dispose of disposals.splice(0)) dispose();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

/**
 * The frames over the real deck store and the real feed, its IPC doors
 * faked: each message is answered with HANDSHAKE, and `hear` gives a
 * snapshot. Started, with this page's chrome — `chrome` — and the deck's
 * members fed, as the runtime and the app do.
 */
function rig(initial: DeckState, door: typeof arrangementFrame, chrome: Chrome | null = CHROME) {
  const store = createDeckStore(initial);
  let onSnapshot: ((snapshot: Snapshot) => void) | null = null;
  const fed = vi.fn((_message: Feed) => Promise.resolve(fedAs(HANDSHAKE)));
  const feed = createArrangementFeed({
    feed: fed,
    subscribe: (listener) => {
      onSnapshot = listener;
      return Promise.resolve();
    },
    deck: store,
  });
  const frames = createStageFrames({ deck: store, door, feed });
  feed.start();
  frames.start();
  feed.chrome(chrome);
  feed.members("loaded");
  disposals.push(() => {
    frames.dispose();
    feed.dispose();
  });
  return {
    store,
    frames,
    feed,
    /** The kinds of the messages fed so far, in order. */
    fedKinds: () => fed.mock.calls.map(([message]) => message.kind),
    hear(seen: number, status: Pick<Snapshot, "storage" | "version"> = {}) {
      if (onSnapshot === null) throw new Error("nothing subscribed to the snapshot");
      onSnapshot({ seen, read: true, teams: [], ...status });
    },
    /** The frame `projectId` shows in `state`. */
    frameIn: (state: DeckState, projectId: string) => frames.of(projectIn(state, projectId), state.viewByProject[projectId]),
  };
}

/** A rig whose machine took the deck's members, its first fill in. */
async function filled(initial: DeckState, door: typeof arrangementFrame) {
  const deck = rig(initial, door);
  deck.hear(HANDSHAKE);
  await flush();
  return deck;
}

describe("the first fill", () => {
  it("waits for the snapshot that says the machine took this page's deck, then gives every project on the stage its frame in one call", async () => {
    const door = frameDoor();
    const deck = rig(DECK, door.door);
    await flush();
    deck.hear(HANDSHAKE - 1);
    await flush();
    expect(door.calls).toEqual([]);
    expect(deck.frames.filled()).toBe(false);

    vi.useFakeTimers();
    door.hold();
    deck.hear(HANDSHAKE);
    await vi.advanceTimersByTimeAsync(5_100);
    expect(deck.frames.filled()).toBe(false);
    door.release();
    await vi.advanceTimersByTimeAsync(0);
    expect(door.calls).toEqual([[askIn(DECK, "ws-1"), askIn(DECK, "ws-2")]]);
    expect(deck.frames.filled()).toBe(true);
    for (const projectId of ["ws-1", "ws-2"]) {
      const ask = askIn(DECK, projectId);
      expect(deck.frameIn(DECK, projectId)).toEqual({ ask, frame: shownFrame(ask) });
    }
    expect(deck.frameIn(DECK, "ws-3")).toBeNull();
  });

  it("leaves a switch of the project on screen a synchronous read: its frame is already in", async () => {
    const door = frameDoor();
    const deck = await filled(DECK, door.door);
    deck.store.dispatch({ type: "selectProject", id: "ws-2" });
    const now = deck.store.getSnapshot();
    expect(now.activeId).toBe("ws-2");
    expect(deck.frameIn(now, "ws-2")).toEqual({ ask: askIn(now, "ws-2"), frame: shownFrame(askIn(now, "ws-2")) });
    expect(door.calls).toHaveLength(1);
  });

  it.each(["lost", "answered"])("shows the first usable frame when the retry is %s", async (retry) => {
    vi.useFakeTimers();
    const first = frameDoor();
    const second = frameDoor();
    first.hold();
    second.hold();
    let door = first;
    const deck = rig(ONE, (asks) => door.door(asks));
    deck.hear(HANDSHAKE);
    await vi.advanceTimersByTimeAsync(5_100);
    door = second;
    deck.hear(HANDSHAKE + 1);
    expect(second.calls).toEqual([[askIn(ONE, "ws-1")]]);

    if (retry === "answered") second.release();
    await vi.advanceTimersByTimeAsync(0);
    const before = deck.frameIn(ONE, "ws-1");
    const changed = vi.fn();
    deck.frames.subscribe(changed);
    first.release();
    await vi.advanceTimersByTimeAsync(0);
    expect(deck.frames.filled()).toBe(true);
    if (retry === "lost") {
      expect(before).toBeNull();
      expect(changed).toHaveBeenCalledOnce();
    } else {
      expect(deck.frameIn(ONE, "ws-1")).toBe(before);
      expect(changed).not.toHaveBeenCalled();
    }
  });

  it.each(["cached", "in flight", "timed out"])("replaces a temporary frame (%s) when the same key recovers", async (initial) => {
    vi.useFakeTimers();
    const temporaryDoor = frameDoor();
    if (initial !== "cached") temporaryDoor.hold();
    let door = temporaryDoor;
    const deck = rig(ONE, (asks) => door.door(asks));
    deck.hear(HANDSHAKE, { version: 1, storage: { kind: "retryingRead" } });
    await vi.advanceTimersByTimeAsync(initial === "timed out" ? 5_100 : 0);
    const temporary = deck.frameIn(ONE, "ws-1");
    expect(temporary === null).toBe(initial !== "cached");
    expect(temporaryDoor.calls).toEqual([[askIn(ONE, "ws-1")]]);

    door = frameDoor();
    door.hold();
    door.rev = 20;
    deck.hear(HANDSHAKE, { version: 20 });
    if (initial === "in flight") temporaryDoor.release();
    await vi.advanceTimersByTimeAsync(0);
    expect(deck.frameIn(ONE, "ws-1")).toBe(temporary);
    expect(door.calls).toEqual([[askIn(ONE, "ws-1")]]);
    door.release();
    await vi.advanceTimersByTimeAsync(0);
    const recovered = deck.frameIn(ONE, "ws-1");
    expect(recovered).not.toBe(temporary);
    expect(recovered).not.toBeNull();

    temporaryDoor.release();
    await vi.advanceTimersByTimeAsync(0);
    expect(deck.frameIn(ONE, "ws-1")).toBe(recovered);
    deck.hear(HANDSHAKE, { version: 21 });
    expect(door.calls).toHaveLength(1);
  });

  it("logs the fault of a fill that failed and asks again on the next snapshot, not before", async () => {
    const warn = vi.spyOn(log, "warn");
    const door = frameDoor();
    door.fail({ kind: "refused", why: { kind: "noChrome" } });
    const deck = await filled(DECK, door.door);
    expect(door.calls).toHaveLength(1);
    expect(warn).toHaveBeenCalledWith(
      "web:stage",
      'the stage\'s frames were not filled, the frames failed: {"kind":"refused","why":{"kind":"noChrome"}}',
    );
    expect(deck.frames.filled()).toBe(false);
    await flush();
    expect(door.calls).toHaveLength(1);

    deck.hear(HANDSHAKE + 1);
    await flush();
    expect(door.calls).toEqual([
      [askIn(DECK, "ws-1"), askIn(DECK, "ws-2")],
      [askIn(DECK, "ws-1"), askIn(DECK, "ws-2")],
    ]);
    expect(deck.frames.filled()).toBe(true);
  });

  it("fills a deck written past the writers — a hydrate — and is not filled until it has", async () => {
    const door = frameDoor();
    const deck = await filled(deckState({}), door.door);
    expect(deck.frames.filled()).toBe(true);
    expect(door.calls).toEqual([]);
    const told = vi.fn();
    deck.frames.subscribe(told);

    door.hold();
    deck.store.dispatch({ type: "hydrate", state: DECK });
    expect(deck.frames.filled()).toBe(false);
    await flush();
    expect(deck.frames.filled()).toBe(false);
    expect(door.calls).toEqual([[askIn(DECK, "ws-1"), askIn(DECK, "ws-2")]]);
    expect(told).not.toHaveBeenCalled();

    door.release();
    await flush();
    expect(deck.frames.filled()).toBe(true);
    expect(told).toHaveBeenCalled();
  });
});

describe("prepare", () => {
  it.each(["same key and revision", "new key", "new revision"])("retries a deck write with %s while the first answer is still out", async (retry) => {
    const first = frameDoor();
    const second = frameDoor();
    const initial = frameDoor();
    let door = initial;
    const deck = await filled(ONE, (asks) => door.door(asks));
    const writes = createDeckWrites(deck.store, deck.frames, deck.feed);
    disposals.push(writes.dispose);
    vi.useFakeTimers();

    first.hold();
    door = first;
    const attempt = writes.write((draft) => draft.toggleMinimize("ws-1", "pane-2"));
    await vi.advanceTimersByTimeAsync(5_100);
    expect(await attempt).toEqual({ kind: "failed", fault: { kind: "unreachable" } });
    expect(deck.store.getSnapshot().viewByProject["ws-1"]?.minimized).toBeUndefined();

    second.hold();
    const renew = retry === "new revision" ? { team: "team-1", rev: 2 } : undefined;
    second.rev = renew?.rev ?? first.rev;
    door = second;
    const pane = retry === "new key" ? "pane-1" : "pane-2";
    const next = after(ONE, { type: "toggleMinimize", projectId: "ws-1", paneId: pane });
    const retried = settled(writes.write((draft) => draft.toggleMinimize("ws-1", pane), renew));
    await vi.advanceTimersByTimeAsync(0);
    expect(second.calls).toEqual([[askIn(next, "ws-1")]]);

    first.release();
    await vi.advanceTimersByTimeAsync(0);
    if (retry === "same key and revision") {
      expect(retried()).toMatchObject({ kind: "written", changed: true });
      await vi.advanceTimersByTimeAsync(5_100);
    } else {
      expect(retried()).toBeUndefined();
      expect(deck.frameIn(after(ONE, MINIMIZE_2), "ws-1")).toBeNull();
      second.release();
      await vi.advanceTimersByTimeAsync(0);
    }
    expect(retried()).toMatchObject({ kind: "written", changed: true });
    expect(deck.store.getSnapshot().viewByProject["ws-1"]?.minimized).toEqual([pane]);
    expect(second.calls).toHaveLength(1);
  });

  it("is ready in a microtask, without the door, when every frame of the next deck is in", async () => {
    const door = frameDoor();
    const deck = await filled(DECK, door.door);
    const next = after(DECK, { type: "selectPane", projectId: "ws-1", paneId: "pane-2" }, { type: "selectProject", id: "ws-2" });
    const prepared = settled(deck.frames.prepare(next));
    await Promise.resolve();
    expect(prepared()).toEqual({ kind: "ready" });
    expect(door.calls).toHaveLength(1);
  });

  it("asks the frames the next deck lacks in one call, and no key another call is asking already", async () => {
    const door = frameDoor();
    const deck = rig(DECK, door.door);
    door.hold();
    deck.hear(HANDSHAKE);
    await flush();
    expect(door.calls).toEqual([[askIn(DECK, "ws-1"), askIn(DECK, "ws-2")]]);

    // ws-1 hides a member, ws-3 opens its team, ws-2 is as it was — its
    // key is the fill's, still out.
    const next = after(DECK, MINIMIZE_2, { type: "openTeam", projectId: "ws-3", teamId: "team-3" });
    const prepared = settled<Prepared>(deck.frames.prepare(next));
    await flush();
    expect(door.calls).toEqual([
      [askIn(DECK, "ws-1"), askIn(DECK, "ws-2")],
      [askIn(next, "ws-1"), askIn(next, "ws-3")],
    ]);
    expect(prepared()).toBeUndefined();

    door.release();
    await flush();
    expect(prepared()).toEqual({ kind: "ready" });
    for (const projectId of ["ws-1", "ws-2", "ws-3"]) expect(deck.frameIn(next, projectId)).not.toBeNull();
  });

  it("asks the door nothing before the machine took this page's deck: a deck prepared before then is asked after", async () => {
    const door = frameDoor();
    const deck = rig(ONE, door.door);
    await flush();
    const next = after(ONE, MINIMIZE_2);
    const prepared = settled<Prepared>(deck.frames.prepare(next));
    await flush();
    expect(door.calls).toEqual([]);
    expect(prepared()).toBeUndefined();

    deck.hear(HANDSHAKE);
    await flush();
    expect(door.calls).toEqual([[askIn(ONE, "ws-1")], [askIn(next, "ws-1")]]);
    expect(prepared()).toEqual({ kind: "ready" });
  });

  it("waits for nothing, before the machine took this page's deck too, when the next deck asks no frame the deck shown does not", async () => {
    const door = frameDoor();
    const deck = rig(ONE, door.door);
    await flush();
    const next = after(ONE, { type: "renamePane", projectId: "ws-1", paneId: "pane-1", name: "Build" });
    expect(askIn(next, "ws-1")).toEqual(askIn(ONE, "ws-1"));
    const prepared = settled<Prepared>(deck.frames.prepare(next));
    await Promise.resolve();
    expect(prepared()).toEqual({ kind: "ready" });
    expect(door.calls).toEqual([]);

    // A team renewed is asked for all the same, once the machine took the deck.
    const renewing = settled<Prepared>(deck.frames.prepare(next, { team: "team-1", rev: 1 }));
    await flush();
    expect(renewing()).toBeUndefined();
    deck.hear(HANDSHAKE);
    await flush();
    expect(renewing()).toEqual({ kind: "ready" });
  });

  it("answers the door's fault, and the frames stay as they were", async () => {
    const door = frameDoor();
    const deck = await filled(ONE, door.door);
    door.fail({ kind: "unreachable" });
    const next = after(ONE, MINIMIZE_2);
    expect(await deck.frames.prepare(next)).toEqual({ kind: "failed", fault: { kind: "unreachable" } });
    expect(deck.frameIn(next, "ws-1")).toBeNull();
    expect(deck.frameIn(ONE, "ws-1")).not.toBeNull();
  });
});

describe("a page whose chrome did not read", () => {
  it("feeds none and waits for the machine to take its deck all the same: the frames are asked of the door then, and a prepare answers its refusal — no write waits for good", async () => {
    const door = frameDoor();
    const deck = rig(ONE, door.door, null);
    await flush();
    expect(deck.fedKinds()).toEqual(["deck"]);
    expect(door.calls).toEqual([]);

    deck.hear(HANDSHAKE);
    await flush();
    expect(door.calls).toEqual([[askIn(ONE, "ws-1")]]);

    door.fail({ kind: "refused", why: { kind: "noChrome" } });
    const prepared = settled(deck.frames.prepare(after(ONE, MINIMIZE_2)));
    await flush();
    expect(prepared()).toEqual({ kind: "failed", fault: { kind: "refused", why: { kind: "noChrome" } } });
  });
});

describe("an answer", () => {
  it.each([1, 2])("keeps the newer request's frame when an older request at revision %i arrives last", async (rev) => {
    const slow = frameDoor();
    slow.hold();
    slow.rev = rev;
    const fast = frameDoor();
    fast.rev = 2;
    let route = slow;
    const deck = await filled(ONE, (asks) => route.door(asks));
    expect(slow.calls).toEqual([[askIn(ONE, "ws-1")]]);
    route = fast;

    // The deck moves past the writers, and the next prepare lets go of its
    // first key while the slow call is still out.
    deck.store.dispatch(MINIMIZE_2);
    await flush();
    expect(await deck.frames.prepare(deck.store.getSnapshot())).toEqual({ kind: "ready" });

    // The key comes back: asked again, answered at once, at state 2.
    deck.store.dispatch(MINIMIZE_2);
    await flush();
    const back = deck.store.getSnapshot();
    expect(askIn(back, "ws-1")).toEqual(askIn(ONE, "ws-1"));
    expect(fast.calls).toEqual([[askIn(after(ONE, MINIMIZE_2), "ws-1")], [askIn(ONE, "ws-1")]]);
    const newer = deck.frameIn(back, "ws-1");
    expect(newer).not.toBeNull();

    slow.release();
    await flush();
    expect(deck.frameIn(back, "ws-1")).toBe(newer);
  });

  it("for a key nobody waits for any more is not laid in", async () => {
    const door = frameDoor();
    const deck = rig(ONE, door.door);
    door.hold();
    deck.hear(HANDSHAKE);
    await flush();
    // The deck moves past the writers while the fill is out, and a writer's
    // prepare keeps only the deck shown and the next one: the first key
    // left with the deck that had it.
    deck.store.dispatch(MINIMIZE_2);
    await flush();
    const prepared = settled(deck.frames.prepare(deck.store.getSnapshot()));
    expect(door.calls).toEqual([[askIn(ONE, "ws-1")], [askIn(deck.store.getSnapshot(), "ws-1")]]);

    door.release();
    await flush();
    expect(prepared()).toEqual({ kind: "ready" });
    expect(deck.frameIn(deck.store.getSnapshot(), "ws-1")).not.toBeNull();
    expect(deck.frameIn(ONE, "ws-1")).toBeNull();
  });
});

/** team-1's shape changed at the machine's state `rev`. */
const renewed = (rev: number) => ({ team: "team-1", rev });

describe("a shape's revision", () => {
  it("makes a frame of the same key laid on an older state lack for a prepare: the door is asked again, and the prepare is ready once one of that state is in", async () => {
    const door = frameDoor();
    const deck = await filled(ONE, door.door);
    door.hold();
    // A renewal at the state the frame was laid on asks nothing.
    const atOne = settled(deck.frames.prepare(ONE, renewed(1)));
    await Promise.resolve();
    expect(atOne()).toEqual({ kind: "ready" });
    expect(door.calls).toEqual([[askIn(ONE, "ws-1")]]);

    door.rev = 2;
    const prepared = settled<Prepared>(deck.frames.prepare(ONE, renewed(2)));
    await flush();
    expect(door.calls).toEqual([[askIn(ONE, "ws-1")], [askIn(ONE, "ws-1")]]);
    expect(prepared()).toBeUndefined();

    door.give();
    await flush();
    expect(prepared()).toEqual({ kind: "ready" });
    expect(door.calls).toHaveLength(2);
  });

  it("shows the frame held until the new one is laid by the same key: no hole", async () => {
    const door = frameDoor();
    const deck = await filled(ONE, door.door);
    const held = deck.frameIn(ONE, "ws-1");
    expect(held).not.toBeNull();
    const told = vi.fn();
    deck.frames.subscribe(told);

    door.hold();
    door.rev = 2;
    void deck.frames.prepare(ONE, renewed(2));
    await flush();
    expect(deck.frameIn(ONE, "ws-1")).toBe(held);
    expect(told).not.toHaveBeenCalled();

    door.give();
    await flush();
    const laid = deck.frameIn(ONE, "ws-1");
    expect(laid).not.toBeNull();
    expect(laid).not.toBe(held);
    expect(told).toHaveBeenCalled();
  });

  it("asks a key again when its answer came below the floor, and is not ready until one of the floor's state is in", async () => {
    const door = frameDoor();
    const deck = await filled(ONE, door.door);
    // The door answers this call at state 1: below the floor.
    door.hold();
    const prepared = settled<Prepared>(deck.frames.prepare(ONE, renewed(2)));
    await flush();
    expect(door.calls).toHaveLength(2);

    door.rev = 2;
    door.give();
    await flush();
    expect(door.calls).toEqual([[askIn(ONE, "ws-1")], [askIn(ONE, "ws-1")], [askIn(ONE, "ws-1")]]);
    expect(prepared()).toBeUndefined();

    door.give();
    await flush();
    expect(prepared()).toEqual({ kind: "ready" });
    expect(door.calls).toHaveLength(3);
  });

  it("lays no late answer of an older state over the new one, nor takes it for the key being in", async () => {
    // A slow door, held, at the machine's state 1, and a fast one at 2.
    const slow = frameDoor();
    slow.hold();
    slow.rev = 1;
    const fast = frameDoor();
    fast.rev = 2;
    let route = slow;
    const deck = await filled(ONE, (asks) => route.door(asks));
    expect(slow.calls).toEqual([[askIn(ONE, "ws-1")]]);
    route = fast;

    // The key leaves and comes back while the slow call is out: asked
    // again, answered at once, at state 2.
    deck.store.dispatch(MINIMIZE_2);
    await flush();
    expect(await deck.frames.prepare(deck.store.getSnapshot())).toEqual({ kind: "ready" });
    deck.store.dispatch(MINIMIZE_2);
    await flush();
    expect(fast.calls).toHaveLength(2);
    const newer = deck.frameIn(ONE, "ws-1");
    expect(newer).not.toBeNull();

    // The team's shape changes at state 3: the frame of state 2 is stale,
    // and asked again.
    fast.hold();
    fast.rev = 3;
    const prepared = settled<Prepared>(deck.frames.prepare(ONE, renewed(3)));
    await flush();
    expect(fast.calls).toHaveLength(3);

    slow.release();
    await flush();
    expect(deck.frameIn(ONE, "ws-1")).toBe(newer);
    expect(prepared()).toBeUndefined();

    fast.give();
    await flush();
    expect(prepared()).toEqual({ kind: "ready" });
    expect(deck.frameIn(ONE, "ws-1")).not.toBe(newer);
  });

  it("lays no answer below its team's floor: a shape taken back before its frame came in never shows, the frame held stays until one of the floor's state is in", async () => {
    const door = frameDoor();
    const deck = await filled(ONE, door.door);
    const held = deck.frameIn(ONE, "ws-1");
    // A shape at state 2 whose frame the door did not give; the next
    // snapshot asks for it again, and its answer is out a while.
    door.fail({ kind: "unreachable" });
    door.rev = 2;
    expect(await deck.frames.prepare(ONE, renewed(2))).toEqual({ kind: "failed", fault: { kind: "unreachable" } });
    door.hold();
    deck.hear(HANDSHAKE + 1);
    await flush();
    expect(door.calls).toHaveLength(3);

    // Taken back at state 3 before that answer came in.
    door.rev = 3;
    const prepared = settled<Prepared>(deck.frames.prepare(ONE, renewed(3)));
    await flush();
    const told = vi.fn();
    deck.frames.subscribe(told);

    door.give();
    await flush();
    expect(deck.frameIn(ONE, "ws-1")).toBe(held);
    expect(told).not.toHaveBeenCalled();
    expect(prepared()).toBeUndefined();
    expect(door.calls).toHaveLength(4);

    door.give();
    await flush();
    expect(prepared()).toEqual({ kind: "ready" });
    expect(deck.frameIn(ONE, "ws-1")).not.toBe(held);
    expect(told).toHaveBeenCalled();
  });

  it("leaves the keys of every other team as they are", async () => {
    const door = frameDoor();
    const deck = await filled(DECK, door.door);
    door.hold();
    door.rev = 2;
    const prepared = settled<Prepared>(deck.frames.prepare(DECK, renewed(2)));
    await flush();
    expect(door.calls).toEqual([[askIn(DECK, "ws-1"), askIn(DECK, "ws-2")], [askIn(DECK, "ws-1")]]);

    door.give();
    await flush();
    expect(prepared()).toEqual({ kind: "ready" });
    expect(door.calls).toHaveLength(2);
  });

  it("only rises: a renewal at an older state leaves a frame stale", async () => {
    const door = frameDoor();
    const deck = await filled(ONE, door.door);
    door.fail({ kind: "unreachable" });
    door.rev = 3;
    expect(await deck.frames.prepare(ONE, renewed(3))).toEqual({ kind: "failed", fault: { kind: "unreachable" } });

    door.hold();
    const prepared = settled<Prepared>(deck.frames.prepare(ONE, renewed(1)));
    await flush();
    expect(door.calls).toHaveLength(3);
    expect(prepared()).toBeUndefined();

    door.give();
    await flush();
    expect(prepared()).toEqual({ kind: "ready" });
  });

  it("is filled on the next snapshot after a prepare the door failed: the stale key is asked again, the frame held shown meanwhile", async () => {
    const door = frameDoor();
    const deck = await filled(ONE, door.door);
    const held = deck.frameIn(ONE, "ws-1");
    door.fail({ kind: "unreachable" });
    door.rev = 2;
    expect(await deck.frames.prepare(ONE, renewed(2))).toEqual({ kind: "failed", fault: { kind: "unreachable" } });
    expect(deck.frameIn(ONE, "ws-1")).toBe(held);
    expect(door.calls).toHaveLength(2);

    door.hold();
    deck.hear(HANDSHAKE + 1);
    await flush();
    expect(door.calls).toEqual([[askIn(ONE, "ws-1")], [askIn(ONE, "ws-1")], [askIn(ONE, "ws-1")]]);

    door.give();
    await flush();
    expect(deck.frameIn(ONE, "ws-1")).not.toBe(held);
    const prepared = settled(deck.frames.prepare(ONE, renewed(2)));
    await Promise.resolve();
    expect(prepared()).toEqual({ kind: "ready" });
    expect(door.calls).toHaveLength(3);
  });
});
