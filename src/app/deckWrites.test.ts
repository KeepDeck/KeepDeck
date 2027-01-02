import { afterEach, describe, expect, it } from "vitest";
import type { DeckState } from "../domain/deck";
import { deckState, teamedProject } from "../domain/deck/reducer.testSupport";
import { createDeckStore } from "./deckStore";
import { createDeckWrites } from "./deckWrites";
import { arrivalFeed, deckQueue } from "./deckWrites.test-support";
import { createStageFrames } from "./stageFrames";
import { frameDoor, type FrameDoor } from "./stageFrames.test-support";

/** One project, its team of three open. */
const DECK = deckState({
  projects: [teamedProject("ws-1", ["pane-1", "pane-2", "pane-3"], "team-1")],
  activeId: "ws-1",
  viewByProject: { "ws-1": { teamOpen: "team-1" } },
});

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

const minimizedIn = (state: DeckState) => state.viewByProject["ws-1"]?.minimized;

const disposals: (() => void)[] = [];
afterEach(() => {
  for (const dispose of disposals.splice(0)) dispose();
});

/**
 * The queue over the real deck store and the real frames, through `door`
 * (deckQueue), the first fill given its turn.
 */
async function rig(door: FrameDoor = frameDoor()) {
  const store = createDeckStore(DECK);
  const queue = deckQueue(store, door);
  disposals.push(queue.dispose);
  await flush();
  return { store, ...queue };
}

describe("the queue", () => {
  it("writes a write that came while another writer waited for its frame after that one", async () => {
    const deck = await rig();
    deck.door.hold();
    const first = deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-2"));
    const planned: (readonly string[] | undefined)[] = [];
    const second = deck.writes.write((draft) => {
      planned.push(minimizedIn(draft.getSnapshot()));
      draft.toggleMinimize("ws-1", "pane-3");
    });
    await flush();
    expect(planned).toEqual([]);
    expect(deck.store.revision()).toBe(0);

    deck.door.release();
    expect(await first).toMatchObject({ kind: "written", changed: true, revision: 1 });
    expect(await second).toMatchObject({ kind: "written", changed: true, revision: 2 });
    expect(planned).toEqual([["pane-2"]]);
    expect(minimizedIn(deck.store.getSnapshot())).toEqual(["pane-2", "pane-3"]);
    expect(deck.unframed).toEqual([]);
  });

  it("writes each deck only with its frame already in: a listener of the store finds it on every change", async () => {
    const deck = await rig();
    const writes = await Promise.all([
      deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-2")),
      deck.writes.write((draft) => draft.toggleFocus("ws-1", "pane-1")),
      deck.writes.write((draft) => draft.toggleFocus("ws-1", "pane-1")),
      deck.writes.write((draft) => draft.closeTeam("ws-1")),
      deck.writes.write((draft) => draft.openTeam("ws-1", "team-1")),
      deck.writes.write((draft) => draft.closeAgent("ws-1", "pane-3")),
    ]);
    expect(writes.map((written) => written.kind === "written" && written.revision)).toEqual([1, 2, 3, 4, 5, 6]);
    expect(deck.store.revision()).toBe(6);
    expect(deck.unframed).toEqual([]);
  });

  it("lands a step of several transitions as one change: a listener hears once, of the deck it makes, whose frame alone was asked", async () => {
    // Two members of the open team closed in one write: the deck between the
    // two — pane-2 and pane-3 on the grid — is no deck the step prepared.
    const deck = await rig();
    const asked = deck.door.calls.length;
    const heard: string[][] = [];
    deck.store.subscribe(() => heard.push(deck.store.getSnapshot().projects[0].panes.map((pane) => pane.id)));

    const written = await deck.writes.write((draft) => {
      draft.closeAgent("ws-1", "pane-1");
      draft.closeAgent("ws-1", "pane-2");
    });

    expect(written).toMatchObject({ kind: "written", changed: true, revision: 1 });
    expect(heard).toEqual([["pane-3"]]);
    expect(deck.unframed).toEqual([]);
    expect(deck.door.calls.slice(asked)).toEqual([[expect.objectContaining({ team: "team-1", members: ["pane-3"] })]]);
  });

  it("acknowledges the revision that landed even when a listener dispatches another change", async () => {
    const deck = await rig();
    const stop = deck.store.subscribe(() => {
      stop();
      deck.store.dispatch({ type: "selectPane", projectId: "ws-1", paneId: "pane-3" });
    });

    const written = await deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-2"));

    expect(written).toMatchObject({ kind: "written", changed: true, revision: 1 });
    expect(deck.store.revision()).toBe(2);
  });

  it("plans a step again on the deck written past it while it waited, and the repeat's frame is already in", async () => {
    const deck = await rig();
    deck.door.hold();
    const selected: (string | undefined)[] = [];
    const written = deck.writes.write((draft) => {
      selected.push(draft.getSnapshot().viewByProject["ws-1"]?.select);
      draft.toggleMinimize("ws-1", "pane-2");
      return selected.length;
    });
    await flush();
    expect(deck.door.calls).toHaveLength(2);

    deck.store.dispatch({ type: "selectPane", projectId: "ws-1", paneId: "pane-3" });
    deck.door.release();
    expect(await written).toEqual({ kind: "written", value: 2, changed: true, revision: 2 });
    expect(selected).toEqual([undefined, "pane-3"]);
    expect(deck.door.calls).toHaveLength(2);
    expect(deck.store.getSnapshot().viewByProject["ws-1"]).toMatchObject({ select: "pane-3", minimized: ["pane-2"] });
    expect(deck.unframed).toEqual([]);
  });

  it("plans a step again whose basis moved while it waited, though the deck did not, and writes the repeat's deck with its frame in", async () => {
    const deck = await rig();
    deck.door.hold();
    let moved = false;
    const planned: boolean[] = [];
    const hide = () => (moved ? "pane-3" : "pane-2");
    const written = deck.writes.write(
      (draft) => {
        planned.push(moved);
        draft.toggleMinimize("ws-1", hide());
        return hide();
      },
      undefined,
      () => moved,
    );
    await flush();
    expect(planned).toEqual([false]);

    moved = true;
    deck.door.release();
    expect(await written).toEqual({ kind: "written", value: "pane-3", changed: true, revision: 1 });
    expect(planned).toEqual([false, true]);
    expect(minimizedIn(deck.store.getSnapshot())).toEqual(["pane-3"]);
    expect(deck.unframed).toEqual([]);
  });

  it("plans a step again whose basis moved while it waited even when the frames it no longer needs failed", async () => {
    const deck = await rig();
    deck.door.hold();
    deck.door.fail({ kind: "unreachable" });
    let moved = false;
    const written = deck.writes.write(
      (draft) => {
        if (!moved) draft.toggleMinimize("ws-1", "pane-2");
      },
      undefined,
      () => moved,
    );
    await flush();

    moved = true;
    deck.door.release();
    expect(await written).toEqual({ kind: "written", value: undefined, changed: false, revision: 0 });
    expect(minimizedIn(deck.store.getSnapshot())).toBeUndefined();
  });

  it("does what a write does as it lands right before its deck is heard: only the plan that lands, and none that writes nothing", async () => {
    const deck = await rig();
    const said: string[] = [];
    deck.store.subscribe(() => said.push("heard"));
    deck.door.hold();
    let moved = false;
    const written = deck.writes.write(
      (draft) => {
        const plan = moved ? "again" : "first";
        draft.toggleMinimize("ws-1", "pane-2");
        draft.landing(() => said.push(`landed ${plan}`));
      },
      undefined,
      () => moved,
    );
    await flush();
    moved = true;
    deck.door.release();
    await written;
    expect(said).toEqual(["landed again", "heard"]);

    said.length = 0;
    // Changing nothing, or failing at the door, it does not land.
    await deck.writes.write((draft) => draft.landing(() => said.push("landed unchanged")));
    deck.door.hold();
    deck.door.fail({ kind: "unreachable" });
    const failed = deck.writes.write((draft) => {
      draft.toggleMinimize("ws-1", "pane-3");
      draft.landing(() => said.push("landed failed"));
    });
    deck.door.release();
    expect(await failed).toMatchObject({ kind: "failed" });
    expect(said).toEqual([]);
  });

  it("writes nothing on the door's fault, answers it, and goes on to the next step", async () => {
    const deck = await rig();
    deck.door.hold();
    deck.door.fail({ kind: "unreachable" });
    const failed = deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-2"));
    const next = deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-3"));

    deck.door.release();
    expect(await failed).toEqual({ kind: "failed", fault: { kind: "unreachable" } });
    expect(await next).toMatchObject({ kind: "written", changed: true, revision: 1 });
    expect(minimizedIn(deck.store.getSnapshot())).toEqual(["pane-3"]);
    expect(deck.unframed).toEqual([]);
  });

  it("answers a plan that changes nothing at once, without the door", async () => {
    // The first fill held: the frame of the deck as it stands is not in.
    const door = frameDoor();
    door.hold();
    const deck = await rig(door);
    const answer = settled(
      deck.writes.write((draft) => {
        draft.toggleFocus("ws-9", "pane-1");
        return draft.hasPane("ws-1", "pane-2");
      }),
    );
    await flush();
    expect(answer()).toEqual({ kind: "written", value: true, changed: false, revision: 0 });
    expect(door.calls).toHaveLength(1);
    door.release();
  });

  it("answers a plan that throws to its own caller, and goes on to the next step", async () => {
    const deck = await rig();
    const thrown = deck.writes.write(() => {
      throw new Error("no plan");
    });
    const next = deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-2"));
    await expect(thrown).rejects.toThrow("no plan");
    expect(await next).toMatchObject({ kind: "written", changed: true, revision: 1 });
  });

  it("writes nothing once the runtime is gone: neither the step waiting for its frame nor one after it", async () => {
    const deck = await rig();
    deck.door.hold();
    const waiting = deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-2"));
    const queued = deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-3"));
    await flush();
    deck.writes.dispose();
    deck.door.release();
    expect(await waiting).toEqual({ kind: "gone" });
    expect(await queued).toEqual({ kind: "gone" });
    expect(deck.store.revision()).toBe(0);
  });

  it("answers gone at once when the runtime goes before the machine took the chrome: the waiting step and the one after it", async () => {
    const store = createDeckStore(DECK);
    const door = frameDoor();
    // The gate never opens: the runtime goes before the machine took this
    // page's chrome.
    const frames = createStageFrames({
      deck: store,
      door: door.door,
      feed: { taken: () => new Promise<void>(() => {}), subscribe: () => () => {} },
    });
    frames.start();
    const writes = createDeckWrites(store, frames, arrivalFeed().feed);
    disposals.push(frames.dispose);
    const waiting = settled(writes.write((draft) => draft.toggleMinimize("ws-1", "pane-2")));
    const queued = settled(writes.write((draft) => draft.toggleMinimize("ws-1", "pane-3")));
    await flush();
    expect(waiting()).toBeUndefined();

    writes.dispose();
    await flush();
    expect(waiting()).toEqual({ kind: "gone" });
    expect(queued()).toEqual({ kind: "gone" });
    expect(store.revision()).toBe(0);
    expect(door.calls).toHaveLength(0);
  });
});

/** A fork seated after pane-1, and another after it. */
const FORK = { team: "team-1", pane: "pane-3", after: "pane-1" };
const SECOND = { team: "team-1", pane: "pane-2", after: "pane-3" };

describe("a step that seats a fork", () => {
  it("tells its arrivals one by one, in order, and asks for its frames and writes the deck only once the last is answered", async () => {
    const deck = await rig();
    const asked = deck.door.calls.length;
    deck.arrivals.hold();
    const written = deck.writes.write((draft) => {
      draft.toggleMinimize("ws-1", "pane-2");
      draft.arrive(FORK);
      draft.arrive(SECOND);
    });
    await flush();
    // The second waits for the first's answer; no frame is asked, nothing written.
    expect(deck.arrivals.told).toEqual([FORK]);
    expect(deck.door.calls).toHaveLength(asked);
    expect(deck.store.revision()).toBe(0);

    deck.arrivals.release();
    expect(await written).toMatchObject({ kind: "written", changed: true, revision: 1 });
    expect(deck.arrivals.told).toEqual([FORK, SECOND]);
    expect(deck.door.calls).toHaveLength(asked + 1);
    expect(minimizedIn(deck.store.getSnapshot())).toEqual(["pane-2"]);
    expect(deck.unframed).toEqual([]);
  });

  it("writes nothing when an arrival gets no answer: failed, the deck as it was, no frame asked — and the queue goes on", async () => {
    const deck = await rig();
    const asked = deck.door.calls.length;
    deck.arrivals.answer({ kind: "fault", fault: { kind: "unreachable" } });
    const failed = deck.writes.write((draft) => {
      draft.toggleMinimize("ws-1", "pane-2");
      draft.arrive(FORK);
    });
    const next = deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-3"));

    expect(await failed).toEqual({ kind: "failed", fault: { kind: "unreachable" } });
    expect(await next).toMatchObject({ kind: "written", changed: true, revision: 1 });
    expect(minimizedIn(deck.store.getSnapshot())).toEqual(["pane-3"]);
    expect(deck.door.calls).toHaveLength(asked + 1);
  });

  it("writes the fork the machine answered it could not put on disk: why is the machine's, the place is held in its state", async () => {
    const deck = await rig();
    deck.arrivals.answer({ kind: "answered", arrival: { kind: "notSaved", unsaved: { kind: "off" } } });
    const written = await deck.writes.write((draft) => {
      draft.toggleMinimize("ws-1", "pane-2");
      draft.arrive(FORK);
    });
    expect(written).toMatchObject({ kind: "written", changed: true, revision: 1 });
    expect(deck.arrivals.told).toEqual([FORK]);
  });

  it("tells its arrival again when it is planned again on a deck written past it while it waited", async () => {
    const deck = await rig();
    deck.arrivals.hold();
    const written = deck.writes.write((draft) => {
      draft.toggleMinimize("ws-1", "pane-2");
      draft.arrive(FORK);
    });
    await flush();
    deck.store.dispatch({ type: "selectPane", projectId: "ws-1", paneId: "pane-3" });
    deck.arrivals.release();

    expect(await written).toMatchObject({ kind: "written", changed: true, revision: 2 });
    expect(deck.arrivals.told).toEqual([FORK, FORK]);
    expect(deck.store.getSnapshot().viewByProject["ws-1"]).toMatchObject({ select: "pane-3", minimized: ["pane-2"] });
    expect(deck.unframed).toEqual([]);
  });

  it("tells nothing of a plan that changes nothing: it is answered unchanged at once", async () => {
    const deck = await rig();
    const written = await deck.writes.write((draft) => {
      draft.toggleFocus("ws-9", "pane-1");
      draft.arrive(FORK);
    });
    expect(written).toEqual({ kind: "written", value: undefined, changed: false, revision: 0 });
    expect(deck.arrivals.told).toEqual([]);
  });

  it("answers gone at once when the runtime goes while an arrival waits for its answer: nothing written, no frame asked", async () => {
    const deck = await rig();
    const asked = deck.door.calls.length;
    deck.arrivals.hold();
    const waiting = settled(
      deck.writes.write((draft) => {
        draft.toggleMinimize("ws-1", "pane-2");
        draft.arrive(FORK);
      }),
    );
    const queued = settled(deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-3")));
    await flush();
    expect(waiting()).toBeUndefined();

    deck.writes.dispose();
    await flush();
    expect(waiting()).toEqual({ kind: "gone" });
    expect(queued()).toEqual({ kind: "gone" });
    deck.arrivals.release();
    await flush();
    expect(deck.store.revision()).toBe(0);
    expect(deck.door.calls).toHaveLength(asked);
  });
});

/** team-1's shape changed at the machine's state 2. */
const RENEW = { team: "team-1", rev: 2 };

describe("a step that renews a team", () => {
  // The door holds every answer here, given only by `give`: a step that
  // asked again is seen waiting, never answered on its own.
  it("waits, even when its plan changes nothing, for the team's frame of the new state, and answers written, unchanged", async () => {
    const deck = await rig();
    const asked = deck.door.calls.length;
    deck.door.hold();
    deck.door.rev = 2;
    const written = settled(deck.writes.write((draft) => draft.hasPane("ws-1", "pane-2"), RENEW));
    await flush();
    expect(deck.door.calls.slice(asked)).toEqual([
      [expect.objectContaining({ team: "team-1", members: ["pane-1", "pane-2", "pane-3"] })],
    ]);
    expect(written()).toBeUndefined();

    deck.door.give();
    await flush();
    expect(written()).toEqual({ kind: "written", value: true, changed: false, revision: 0 });
    expect(deck.store.revision()).toBe(0);
    expect(deck.door.calls).toHaveLength(asked + 1);
  });

  it("answers the door's fault: failed, nothing written, and the queue goes on", async () => {
    const deck = await rig();
    deck.door.hold();
    deck.door.fail({ kind: "unreachable" });
    deck.door.rev = 2;
    const failed = settled(deck.writes.write(() => undefined, RENEW));
    const next = settled(deck.writes.write((draft) => draft.toggleMinimize("ws-1", "pane-2")));
    await flush();
    deck.door.give();
    await flush();
    expect(failed()).toEqual({ kind: "failed", fault: { kind: "unreachable" } });
    expect(deck.store.revision()).toBe(0);

    deck.door.give();
    await flush();
    expect(next()).toMatchObject({ kind: "written", changed: true, revision: 1 });
    expect(minimizedIn(deck.store.getSnapshot())).toEqual(["pane-2"]);
  });

  it("is planned again on a deck written past it while it waited, though its plan changed nothing", async () => {
    const deck = await rig();
    deck.door.hold();
    deck.door.rev = 2;
    const selected: (string | undefined)[] = [];
    const written = settled(
      deck.writes.write((draft) => {
        selected.push(draft.getSnapshot().viewByProject["ws-1"]?.select);
        return selected.length;
      }, RENEW),
    );
    await flush();

    deck.store.dispatch({ type: "selectPane", projectId: "ws-1", paneId: "pane-3" });
    deck.door.give();
    await flush();
    expect(written()).toEqual({ kind: "written", value: 2, changed: false, revision: 1 });
    expect(selected).toEqual([undefined, "pane-3"]);
  });
});
