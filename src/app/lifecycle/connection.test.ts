import { describe, expect, it, vi } from "vitest";
import type { StoredJournal } from "../journalPersistence";
import type { DeckLoad } from "../../domain/lifecycle";
import type { Workspace } from "../../domain/deck";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import type { Due } from "../../ipc/generated/lifecycle/Due";
import { starts, versioned } from "../../ipc/generated/lifecycle/examples";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { StartFacts } from "../../ipc/generated/lifecycle/StartFacts";
import { createDeckStore } from "../deckStore";
import { deckQueue } from "../deckWrites.test-support";
import { createLifecycleSnapshot, type CommandOwner } from "../lifecycleSnapshot";
import { connectLifecycle, type LifecycleConnectionPorts } from "./connection";
import { createDeckCommands } from "./deckCommands";
import { rosterDoors } from "./rosterDoors.test-support";

const settled = () => new Promise<void>((resolve) => setTimeout(resolve, 0));
const BOOTED: Reply = { kind: "answered", answer: { kind: "booted", finishing: [] } };
const BUSY: Reply = { kind: "answered", answer: { kind: "refused", refusal: { kind: "busy" } } };
const PAGE = 2;

const ws: Workspace = { id: "ws-a", instance: createWorkspaceInstance(), name: "web", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null, panes: [] };
const remove: Due = { id: { op: 1, index: 0 }, owner: "deck", cmd: { kind: "removeWorkspace", workspace: ws.id } };
const STARTS: StartFacts = { seq: 3, deckRev: 1, active: "ws-a", catalogReady: false, contextReady: true, workspaces: {}, panes: {} };

function rig(history?: Promise<StoredJournal | null>) {
  const order: string[] = [];
  let loaded: { workspaces: readonly Workspace[]; load: DeckLoad; legacy: boolean } | null = null;
  const loadListeners = new Set<() => void>();
  const ports = {
    sendStartFacts: vi.fn<LifecycleConnectionPorts["sendStartFacts"]>().mockResolvedValue(undefined),
    subscribe: vi.fn<LifecycleConnectionPorts["subscribe"]>(async () => {
      order.push("subscribe");
    }),
    handshake: vi.fn<LifecycleConnectionPorts["handshake"]>(async () => {
      order.push("handshake");
      return BOOTED;
    }),
  };
  const carry = vi.fn<CommandOwner["carry"]>().mockResolvedValue({ kind: "applied", revision: null });
  const owner = { carry };
  const answer = vi.fn(async () => {});
  const snapshot = createLifecycleSnapshot({
    owners: { deck: owner, mail: owner, runState: owner, notices: owner, forkStep: owner, plugins: owner },
    answer, hookEnded: vi.fn(), warn: vi.fn(),
  });
  vi.spyOn(snapshot, "receive");
  let facts = STARTS;
  const resumeStarts = vi.fn((taken: number) => { facts = { ...facts, seq: taken + 1 }; });
  const warn = vi.fn();
  const booted = vi.fn();
  const stopped = vi.fn();
  const migrate = vi.fn();
  const connection = connectLifecycle({
    page: PAGE,
    history,
    migrate,
    ports,
    snapshot,
    loaded: () => loaded,
    subscribeLoaded: (listener) => {
      loadListeners.add(listener);
      return () => loadListeners.delete(listener);
    },
    starts: { current: () => facts, seq: () => facts.seq, resumeAfter: resumeStarts, subscribe: () => () => {} },
    booted,
    stopped,
    warn,
  });
  return {
    order,
    migrate,
    ports,
    snapshot,
    carry,
    answer,
    loadListeners,
    resumeStarts,
    hear(version: number, seq: number | null, open = true, commands: Due[] = [], source = PAGE, page = PAGE) {
      ports.subscribe.mock.calls[0][0]({ kind: "snapshot", versioned: {
        version, snapshot: { ...versioned.snapshot, page, open, commands, starts: seq === null ? null : { ...starts, seq, page: source } },
      } });
    },
    warn,
    booted,
    stopped,
    connection,
    load(load: DeckLoad, workspaces: readonly Workspace[] = [ws]) {
      loaded = { workspaces, load, legacy: !!history };
      for (const listener of [...loadListeners]) listener();
    },
  };
}

describe("connectLifecycle", () => {
  it.each([true, false])("removes a workspace only on the restored deck (present: %s)", async present => {
    const r = rig();
    const store = createDeckStore();
    const queue = deckQueue(store);
    const deck = createDeckCommands(store, queue.writes, rosterDoors(), {
      confirmTeam: vi.fn(),
      confirmDetach: vi.fn(),
      assignments: { observe: vi.fn(), assign: vi.fn() },
      plannedRoleId: vi.fn(), suspendedToTray: vi.fn(),
      facts: { names: vi.fn(), seq: vi.fn(), clearing: vi.fn() }, due: r.snapshot.due,
    });
    r.carry.mockImplementation(deck.carry);
    try {
      await vi.waitFor(() => expect(r.loadListeners.size).toBe(1));
      r.hear(1, 80, true, [remove], 1);
      expect(r.snapshot.current()?.starts?.seq).toBe(80);
      expect(r.carry).not.toHaveBeenCalled();
      expect(r.snapshot.due(remove.id)).toBe(false);
      if (present) store.dispatch({ type: "hydrate", state: { ...store.getSnapshot(), activeId: ws.id, workspaces: [ws] } });
      r.load("loaded", store.getSnapshot().workspaces);
      await vi.waitFor(() => expect(r.ports.sendStartFacts).toHaveBeenCalledOnce());
      r.hear(2, 81, true, [remove], 1);
      expect(r.carry).not.toHaveBeenCalled();
      r.hear(3, 81, true, [remove]);
      await vi.waitFor(() => expect(r.answer).toHaveBeenCalledExactlyOnceWith(remove.id,
        present ? { kind: "applied", revision: 2 } : { kind: "unchanged", revision: 0 }));
      expect(store.getSnapshot().workspaces).toEqual([]);
      r.hear(4, 81, true, [remove]);
      expect(r.carry).toHaveBeenCalledExactlyOnceWith(remove);
    } finally {
      r.connection.dispose();
      deck.dispose();
      queue.dispose();
    }
  });

  it.each(["readFailed", "newer", "quarantineFailed"] as const)("keeps delivery closed after a %s handshake", async load => {
    const r = rig();
    r.ports.handshake.mockImplementationOnce(async () => {
      r.hear(1, STARTS.seq, false, [remove]);
      return BOOTED;
    });
    r.load(load);
    await settled();
    r.hear(2, STARTS.seq, true, [remove]);
    expect(r.carry).not.toHaveBeenCalled();
    expect(r.connection.failed()).toBe(true);
    expect(r.connection.taken()).toBeNull();
  });

  it.each(["stopped", "dispose"] as const)("drops pending delivery when %s beats the handshake reply", async end => {
    const r = rig();
    r.ports.handshake.mockImplementationOnce(async () => {
      r.hear(1, STARTS.seq, true, [remove]);
      if (end === "stopped") r.ports.subscribe.mock.calls[0][0]({ kind: "stopped" });
      else r.connection.dispose();
      return BOOTED;
    });
    r.load("loaded");
    await settled();
    expect(r.connection.failed()).toBe(true);
    expect(r.booted).not.toHaveBeenCalled();
    expect(r.carry).not.toHaveBeenCalled();
  });

  it("subscribes first, then hands over the deck only once it has loaded, and how", async () => {
    const r = rig();
    await settled();
    expect(r.order).toEqual(["subscribe"]);
    expect(r.ports.handshake).not.toHaveBeenCalled();

    r.load("quarantined");
    await settled();
    expect(r.order).toEqual(["subscribe", "handshake"]);
    const [facts, load, starts] = r.ports.handshake.mock.calls[0];
    expect(load).toBe("quarantined");
    expect(facts.workspaces.map((w) => w.id)).toEqual(["ws-a"]);
    // The page's first facts about its panes go with it.
    expect(starts).toBe(STARTS);
    r.hear(1, starts.seq);
    expect(r.booted).toHaveBeenCalledOnce();
    r.connection.dispose();
  });

  it("hands only snapshots for this page to the store, and none after it is disposed", async () => {
    const r = rig();
    await settled();
    r.hear(1, 20, true, [remove], 1, 1);
    expect(r.snapshot.current()).toBeNull();
    r.hear(2, 21);
    expect(r.snapshot.current()?.starts?.seq).toBe(21);
    r.connection.dispose();
    r.hear(3, 22);
    expect(r.snapshot.receive).toHaveBeenCalledTimes(1);
  });

  it("says the machine stopped when its channel says so, and takes nothing for a snapshot", async () => {
    const r = rig();
    await settled();
    const push = r.ports.subscribe.mock.calls[0][0];
    push({ kind: "stopped" });
    expect(r.stopped).toHaveBeenCalledTimes(1);
    expect(r.snapshot.receive).not.toHaveBeenCalled();
  });

  it("connects once: the machine that took the handshake is said to be up", async () => {
    const r = rig();
    r.load("loaded");
    await settled();
    expect(r.order).toEqual(["subscribe", "handshake"]);
    r.hear(1, STARTS.seq - 1, true, [remove]);
    expect(r.carry).not.toHaveBeenCalled();
    expect(r.booted).not.toHaveBeenCalled();
    r.hear(2, STARTS.seq);
    expect(r.booted).toHaveBeenCalledTimes(1);
    expect(r.carry).not.toHaveBeenCalled();
    expect(r.connection.taken()).toBe(STARTS.seq);
    expect(r.resumeStarts).not.toHaveBeenCalled();
  });

  it("joins an open machine after loading, ahead of the latest accepted snapshot, without booting again", async () => {
    const r = rig();
    const observed: number[] = [];
    r.connection.subscribe(() => {
      expect(r.resumeStarts).toHaveBeenCalledWith(48);
      observed.push(r.connection.taken() ?? -1);
    });
    r.hear(4, 48, true, [], 1);
    r.hear(3, 10, true, [], 1);
    expect(r.connection.taken()).toBeNull();
    expect(r.resumeStarts).not.toHaveBeenCalled();
    r.load("loaded");
    await settled();
    expect(r.ports.handshake).not.toHaveBeenCalled();
    r.hear(5, 49);
    r.hear(4, 48);
    expect(observed).toEqual([49]);
    expect(r.resumeStarts).toHaveBeenCalledOnce();
    expect(r.booted).toHaveBeenCalledOnce();
  });

  it("waits for the open machine after Busy, then wakes publishers and stops them on channel loss", async () => {
    const r = rig();
    const changed = vi.fn();
    r.connection.subscribe(changed);
    r.ports.handshake.mockResolvedValueOnce(BUSY);
    r.load("loaded");
    await settled();
    r.hear(1, null, false);
    expect(r.booted).not.toHaveBeenCalled();
    expect(r.connection.taken()).toBeNull();
    expect(changed).not.toHaveBeenCalled();
    r.hear(2, 70, true, [], 1);
    await settled();
    expect(r.ports.handshake).toHaveBeenCalledOnce();
    expect(r.resumeStarts).toHaveBeenCalledWith(70);
    expect(r.connection.taken()).toBeNull();
    expect(r.ports.sendStartFacts).toHaveBeenCalledWith(expect.objectContaining({ seq: 71 }));
    r.hear(3, 71);
    expect(r.connection.taken()).toBe(71);
    expect(r.connection.failed()).toBe(false);
    r.ports.subscribe.mock.calls[0][0]({ kind: "stopped" });
    expect(changed).toHaveBeenCalledTimes(2);
    expect(r.connection.failed()).toBe(true);
    expect(r.connection.taken()).toBeNull();
    expect(r.warn).not.toHaveBeenCalled();
  });

  it("will not replace the machine's roots with an unreadable deck or resume a legacy launch", async () => {
    for (const load of ["readFailed", "loaded"] as const) {
      const r = rig();
      r.hear(2, load === "loaded" ? null : 42);
      r.load(load);
      await settled();
      expect(r.connection.failed()).toBe(true);
      expect(r.connection.taken()).toBeNull();
      expect(r.ports.handshake).not.toHaveBeenCalled();
      expect(r.resumeStarts).not.toHaveBeenCalled();
      expect(r.booted).not.toHaveBeenCalled();
    }
  });

  it("waits for the original session index and carries the migration while the handshake is still waiting for its save", async () => {
    let read!: (value: StoredJournal) => void;
    const r = rig(new Promise(resolve => { read = resolve; }));
    r.ports.handshake.mockImplementationOnce(async () => {
      r.ports.subscribe.mock.calls[0][0]({ kind: "snapshot", versioned: {
        version: 1, snapshot: { ...versioned.snapshot, page: PAGE, open: false, starts: null,
          migration: { revision: 2, folders: {}, starts: {} } },
      } });
      throw new Error("reply lost");
    });
    r.load("loaded");
    await settled();
    expect(r.ports.handshake).not.toHaveBeenCalled();
    read({ records: {}, foreign: false, incomplete: { foreign: 0, garbage: 1, ambiguous: [] } });
    await vi.waitFor(() => expect(r.migrate).toHaveBeenCalledOnce());
    expect(r.booted).not.toHaveBeenCalled();
    expect(r.ports.handshake.mock.calls[0][3]?.history?.garbage).toBe(1);
    r.hear(2, STARTS.seq);
    await vi.waitFor(() => expect(r.booted).toHaveBeenCalledOnce());
    r.connection.dispose();
  });

  it.each(["answered", "lost"])("accepts an early acknowledgement of its own cold handshake (reply %s)", async mode => {
    const r = rig();
    r.ports.handshake.mockImplementationOnce(async () => {
      r.hear(1, STARTS.seq, true, [remove]);
      expect(r.connection.taken()).toBeNull();
      expect(r.carry).not.toHaveBeenCalled();
      if (mode === "lost") throw new Error("transport lost the reply");
      return BOOTED;
    });
    r.load("loaded");
    await settled();
    expect(r.connection.taken()).toBe(STARTS.seq);
    expect(r.resumeStarts).not.toHaveBeenCalled();
    expect(r.carry).toHaveBeenCalledExactlyOnceWith(remove);
    r.connection.dispose();
  });

  it.each(["loaded", "quarantined"] as const)("unlocks %s once on the exact delayed acknowledgement after a lost reply", async load => {
    const r = rig();
    r.ports.handshake.mockRejectedValueOnce(new Error("reply lost"));
    r.load(load);
    await settled();
    r.hear(1, STARTS.seq, true, [remove], PAGE - 1);
    r.hear(2, STARTS.seq, false, [remove]);
    r.hear(3, STARTS.seq - 1, true, [remove]);
    await settled();
    expect(r.connection.failed()).toBe(false);
    expect(r.connection.taken()).toBeNull();
    expect(r.booted).not.toHaveBeenCalled();
    expect(r.carry).not.toHaveBeenCalled();
    expect(r.ports.sendStartFacts).not.toHaveBeenCalled();
    r.hear(4, STARTS.seq, true, [remove]);
    await settled();
    r.hear(5, STARTS.seq);
    expect(r.connection.taken()).toBe(STARTS.seq);
    expect(r.ports.handshake).toHaveBeenCalledOnce();
    expect(r.booted).toHaveBeenCalledOnce();
    expect(r.carry).toHaveBeenCalledExactlyOnceWith(remove);
    expect(r.resumeStarts).not.toHaveBeenCalled();
    r.connection.dispose();
  });

  it("releases a lost handshake on replacement without starting the old page", async () => {
    const r = rig();
    r.ports.handshake.mockRejectedValueOnce(new Error("reply lost"));
    r.load("loaded");
    await settled();
    r.hear(1, STARTS.seq, true, [remove], PAGE + 1, PAGE + 1);
    r.hear(2, STARTS.seq, true, [remove]);
    await settled();
    expect(r.connection.failed()).toBe(true);
    expect(r.booted).not.toHaveBeenCalled();
    expect(r.carry).not.toHaveBeenCalled();
    expect(r.ports.sendStartFacts).not.toHaveBeenCalled();
  });

  it.each(["cold", "resume"])("retries the first %s facts until its own page confirms them", async mode => {
    vi.useFakeTimers();
    const r = rig();
    try {
      const cold = mode === "cold";
      if (!cold) r.hear(1, 80, true, [], 1);
      r.load("loaded");
      await vi.advanceTimersByTimeAsync(0);
      const seq = cold ? STARTS.seq : 81;
      expect(r.ports.sendStartFacts).toHaveBeenCalledTimes(cold ? 0 : 1);
      r.hear(2, seq, true, [remove], 1);
      await vi.advanceTimersToNextTimerAsync();
      expect(r.ports.sendStartFacts).toHaveBeenCalledTimes(cold ? 1 : 2);
      expect(r.ports.sendStartFacts).toHaveBeenLastCalledWith(expect.objectContaining({ seq }));
      expect(r.booted).not.toHaveBeenCalled();
      expect(r.connection.taken()).toBeNull();
      expect(r.carry).not.toHaveBeenCalled();
      r.hear(3, seq);
      await vi.advanceTimersByTimeAsync(0);
      expect(r.connection.taken()).toBe(seq);
      expect(vi.getTimerCount()).toBe(0);
      expect(r.carry).not.toHaveBeenCalled();
    } finally {
      r.connection.dispose();
      vi.useRealTimers();
    }
  });

  it.each([false, true])("stops delivery and retries on page replacement (confirmed: %s)", async confirmed => {
    vi.useFakeTimers();
    const r = rig();
    try {
      r.hear(1, 80, true, [], 1);
      r.load("loaded");
      await vi.advanceTimersByTimeAsync(0);
      if (confirmed) r.hear(2, 81, true, [remove]);
      await vi.advanceTimersByTimeAsync(0);
      expect(vi.getTimerCount()).toBe(1);
      r.hear(3, 81, true, [{ ...remove, id: { op: 2, index: 0 } }], PAGE, PAGE + 1);
      expect(r.connection.failed()).toBe(true);
      expect(r.connection.taken()).toBeNull();
      expect(vi.getTimerCount()).toBe(0);
      expect(r.carry).toHaveBeenCalledTimes(confirmed ? 1 : 0);
      expect(r.stopped).not.toHaveBeenCalled();
    } finally {
      r.connection.dispose();
      vi.useRealTimers();
    }
  });

  it("disposes while waiting for Busy confirmation without publishing even if the snapshot arrives later", async () => {
    const r = rig();
    const changed = vi.fn();
    r.connection.subscribe(changed);
    r.ports.handshake.mockResolvedValueOnce(BUSY);
    r.load("loaded");
    await settled();
    r.connection.dispose();
    r.hear(3, 10);
    await settled();
    expect(changed).toHaveBeenCalledOnce();
    expect(r.connection.failed()).toBe(true);
    expect(r.resumeStarts).not.toHaveBeenCalled();
    expect(r.booted).not.toHaveBeenCalled();
  });

  it("says a handshake that got no answer, or a refusal — nothing else stands in for it", async () => {
    const r = rig();
    r.ports.handshake.mockImplementationOnce(async () => {
      r.hear(1, STARTS.seq, true, [remove]);
      return { kind: "unavailable" };
    });
    r.load("loaded");
    await settled();
    expect(r.carry).not.toHaveBeenCalled();
    expect(r.warn).toHaveBeenCalledWith(expect.stringContaining("no answer"));
    expect(r.booted).not.toHaveBeenCalled();
    expect(r.connection.failed()).toBe(true);
  });
});
