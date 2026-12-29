import { describe, expect, it, vi } from "vitest";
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

const ws: Workspace = { id: "ws-a", instance: createWorkspaceInstance(), name: "web", cwd: "/repo", worktreeBaseDir: null, panes: [] };
const remove: Due = { id: { op: 1, index: 0 }, owner: "deck", cmd: { kind: "removeWorkspace", workspace: ws.id } };
const STARTS: StartFacts = { seq: 3, deckRev: 1, active: "ws-a", catalogReady: false, contextReady: true, workspaces: {}, panes: {} };

function rig() {
  const order: string[] = [];
  let loaded: { workspaces: readonly Workspace[]; load: DeckLoad } | null = null;
  const loadListeners = new Set<() => void>();
  const ports = {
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
  const resumeStarts = vi.fn();
  const warn = vi.fn();
  const booted = vi.fn();
  const stopped = vi.fn();
  const connection = connectLifecycle({
    ports,
    snapshot,
    loaded: () => loaded,
    subscribeLoaded: (listener) => {
      loadListeners.add(listener);
      return () => loadListeners.delete(listener);
    },
    starts: () => STARTS,
    resumeStarts,
    booted,
    stopped,
    warn,
  });
  return {
    order,
    ports,
    snapshot,
    carry,
    answer,
    loadListeners,
    resumeStarts,
    hear(version: number, seq: number | null, open = true, commands: Due[] = []) {
      ports.subscribe.mock.calls[0][0]({ kind: "snapshot", versioned: {
        version, snapshot: { ...versioned.snapshot, open, commands, starts: seq === null ? null : { ...starts, seq } },
      } });
    },
    warn,
    booted,
    stopped,
    connection,
    load(load: DeckLoad, workspaces: readonly Workspace[] = [ws]) {
      loaded = { workspaces, load };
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
      assignments: { observe: vi.fn(), assign: vi.fn() },
      plannedRoleId: vi.fn(), suspendedToTray: vi.fn(),
      facts: { names: vi.fn(), seq: vi.fn(), clearing: vi.fn() }, due: r.snapshot.due,
    });
    r.carry.mockImplementation(deck.carry);
    try {
      await vi.waitFor(() => expect(r.loadListeners.size).toBe(1));
      r.hear(1, 80, true, [remove]);
      expect(r.snapshot.current()?.starts?.seq).toBe(80);
      expect(r.carry).not.toHaveBeenCalled();
      expect(r.snapshot.due(remove.id)).toBe(false);
      if (present) store.dispatch({ type: "hydrate", state: { ...store.getSnapshot(), activeId: ws.id, workspaces: [ws] } });
      r.load("loaded", store.getSnapshot().workspaces);
      await vi.waitFor(() => expect(r.answer).toHaveBeenCalledExactlyOnceWith(remove.id,
        present ? { kind: "applied", revision: 2 } : { kind: "unchanged", revision: 0 }));
      expect(store.getSnapshot().workspaces).toEqual([]);
      r.hear(2, 80, true, [remove]);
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
  });

  it("hands every snapshot to the store, and none after it is disposed", async () => {
    const r = rig();
    await settled();
    const push = r.ports.subscribe.mock.calls[0][0];
    push({ kind: "snapshot", versioned });
    expect(r.snapshot.receive).toHaveBeenCalledWith(versioned);
    r.connection.dispose();
    push({ kind: "snapshot", versioned: { ...versioned, version: versioned.version + 1 } });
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
    expect(r.booted).toHaveBeenCalledTimes(1);
    r.hear(2, STARTS.seq);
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
    r.hear(4, 48);
    r.hear(3, 10);
    expect(r.connection.taken()).toBeNull();
    expect(r.resumeStarts).not.toHaveBeenCalled();
    r.load("loaded");
    await settled();
    expect(r.ports.handshake).not.toHaveBeenCalled();
    r.hear(5, 49);
    r.hear(4, 48);
    expect(observed).toEqual([48, 49]);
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
    r.hear(2, 70);
    await settled();
    expect(r.ports.handshake).toHaveBeenCalledOnce();
    expect(r.resumeStarts).toHaveBeenCalledWith(70);
    expect(r.connection.taken()).toBe(70);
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

  it("does not rebase a cold handshake on its own early acknowledgement", async () => {
    const r = rig();
    r.ports.handshake.mockImplementationOnce(async () => {
      r.hear(1, STARTS.seq, true, [remove]);
      expect(r.connection.taken()).toBeNull();
      expect(r.carry).not.toHaveBeenCalled();
      return BOOTED;
    });
    r.load("loaded");
    await settled();
    expect(r.connection.taken()).toBe(STARTS.seq);
    expect(r.resumeStarts).not.toHaveBeenCalled();
    expect(r.carry).toHaveBeenCalledExactlyOnceWith(remove);
    r.connection.dispose();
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
