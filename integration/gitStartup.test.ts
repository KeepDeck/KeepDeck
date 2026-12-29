import { expect, it, vi } from "vitest";
import { createDeckStore } from "../src/app/deckStore";
import { connectLifecycle, type LifecycleConnectionPorts } from "../src/app/lifecycle/connection";
import { createStartFacts, createStartFactsSender } from "../src/app/lifecycle/startFacts";
import { createGitOperations } from "../src/app/plugins/gitOperations";
import { deckState, workspace } from "../src/domain/deck/reducer.testSupport";
import { gitOperations } from "../src/ipc/gitOperations";
import { starts, versioned } from "../src/ipc/generated/lifecycle/examples";
import type { StartFacts } from "../src/ipc/generated/lifecycle/StartFacts";
import type { Snapshot } from "../src/ipc/generated/lifecycle/Snapshot";

it.each(["restart", "reload"])("opens Git only after lifecycle accepts this page's roots on %s", async mode => {
  const ws = workspace("ws", []);
  const deck = createDeckStore(deckState({ activeId: ws.id, workspaces: [ws] }));
  const facts = createStartFacts({
    deck, agents: () => new Map(), catalogReady: () => true, contextReady: () => true,
    planInputs: vi.fn(), sizeKey: vi.fn(), planOf: vi.fn(), slot: vi.fn(), opened: vi.fn(),
    subscribe: () => () => {},
  });
  const subscribe = vi.fn<LifecycleConnectionPorts["subscribe"]>().mockResolvedValue(undefined);
  const handshake = vi.fn<LifecycleConnectionPorts["handshake"]>().mockResolvedValue({
    kind: "answered", answer: { kind: "booted", finishing: [] },
  });
  let current: Snapshot | null = null;
  const connection = connectLifecycle({
    ports: { subscribe, handshake },
    snapshot: { current: () => current, receive: next => { current = next.snapshot; } },
    loaded: () => ({ workspaces: [ws], load: "loaded" }), subscribeLoaded: () => () => {},
    starts: facts.current, resumeStarts: facts.resumeAfter, booted: vi.fn(), stopped: vi.fn(), warn: vi.fn(),
  });
  const notify = (seq: number) => subscribe.mock.calls[0][0]({ kind: "snapshot", versioned: {
    ...versioned, version: seq, snapshot: { ...versioned.snapshot, open: true, starts: { ...starts, seq } },
  } });
  const send = vi.fn<(set: StartFacts) => Promise<void>>().mockResolvedValue(undefined);
  const sender = createStartFactsSender({ facts, send, taken: connection.taken, subscribe: connection.subscribe, warn: vi.fn() });
  const ipc = {
    ...gitOperations, bind: vi.fn(async () => "owner"), revoke: vi.fn(async () => {}),
    discover: vi.fn<typeof gitOperations.discover>().mockResolvedValue({
      scope: "new", extent: "checkout", linked: false, head: { kind: "unborn", branch: "main" },
    }),
  };
  const git = createGitOperations(deck.workspaceRoots, ipc, { ...connection, requested: facts.seq })(() => true);
  try {
    const pending = git.service.discover({ id: ws.id, instance: ws.instance });
    if (mode === "reload") notify(80);
    await vi.waitFor(() => expect(send.mock.calls.length + handshake.mock.calls.length).toBe(1));
    expect(ipc.bind).not.toHaveBeenCalled();
    const set = mode === "reload" ? send.mock.calls[0][0] : handshake.mock.calls[0][2];
    expect(set.workspaces[ws.id].instance).toBe(ws.instance);
    if (mode === "reload") expect(set.seq).toBeGreaterThan(80);
    notify(set.seq);
    expect(await pending).toMatchObject({ ok: true, value: { scope: "new" } });
    expect(ipc.discover).toHaveBeenCalledExactlyOnceWith("owner", {
      workspace: ws.id, instance: ws.instance, assignedAt: set.workspaces[ws.id].assignedAt, team: null,
    }, 1);
  } finally {
    git.revoke();
    sender.dispose();
    connection.dispose();
    facts.dispose();
  }
});
