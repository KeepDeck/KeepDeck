import { expect, it, vi } from "vitest";
import { createDeckStore } from "../src/app/deckStore";
import { connectLifecycle, type LifecycleConnectionPorts } from "../src/app/lifecycle/connection";
import { createStartFacts } from "../src/app/lifecycle/startFacts";
import { createLifecycleSnapshot } from "../src/app/lifecycleSnapshot";
import { createGitOperations } from "../src/app/plugins/gitOperations";
import { deckState, project as makeProject } from "../src/domain/deck/reducer.testSupport";
import { gitOperations } from "../src/ipc/gitOperations";
import { starts, versioned } from "../src/ipc/generated/lifecycle/examples";

it.each(["restart", "reload"])("opens Git only after lifecycle accepts this page's roots on %s", async mode => {
  const project = makeProject("ws", []);
  const deck = createDeckStore(deckState({ activeId: project.id, projects: [project] }));
  const facts = createStartFacts({
    deck, agents: () => new Map(), catalogReady: () => true, contextReady: () => true,
    planInputs: vi.fn(), sizeKey: vi.fn(), planOf: vi.fn(), slot: vi.fn(), opened: vi.fn(),
    subscribe: () => () => {},
  });
  const subscribe = vi.fn<LifecycleConnectionPorts["subscribe"]>().mockResolvedValue(undefined);
  const handshake = vi.fn<LifecycleConnectionPorts["handshake"]>().mockResolvedValue({
    kind: "answered", answer: { kind: "booted", finishing: [] },
  });
  const owner = { carry: vi.fn() };
  const snapshot = createLifecycleSnapshot({
    owners: { deck: owner, mail: owner, runState: owner, notices: owner, forkStep: owner, plugins: owner },
    answer: vi.fn(), hookEnded: vi.fn(), warn: vi.fn(),
  });
  const send = vi.fn<LifecycleConnectionPorts["sendStartFacts"]>().mockResolvedValue(undefined);
  const page = 2;
  const connection = connectLifecycle({
    page, ports: { subscribe, handshake, sendStartFacts: send },
    snapshot,
    loaded: () => ({ projects: [project], load: "loaded" }), subscribeLoaded: () => () => {},
    starts: facts, booted: vi.fn(), stopped: vi.fn(), warn: vi.fn(),
  });
  let version = 0;
  const notify = (source: number, seq: number) => subscribe.mock.calls[0][0]({ kind: "snapshot", versioned: {
    version: ++version, snapshot: { ...versioned.snapshot, page, commands: [], open: true, starts: { ...starts, page: source, seq } },
  } });
  const ipc = {
    ...gitOperations, bind: vi.fn(async () => "owner"), revoke: vi.fn(async () => {}),
    discover: vi.fn<typeof gitOperations.discover>().mockResolvedValue({
      scope: "new", extent: "checkout", linked: false, head: { kind: "unborn", branch: "main" },
    }),
  };
  const git = createGitOperations(deck.projectRoots, ipc, { ...connection, requested: facts.seq })(() => true);
  try {
    const pending = git.service.discover({ id: project.id, instance: project.instance });
    if (mode === "reload") notify(1, 80);
    await vi.waitFor(() => expect(send.mock.calls.length + handshake.mock.calls.length).toBe(1));
    expect(ipc.bind).not.toHaveBeenCalled();
    const set = mode === "reload" ? send.mock.calls[0][0] : handshake.mock.calls[0][2];
    expect(set.projects[project.id].instance).toBe(project.instance);
    if (mode === "reload") {
      expect(set.seq).toBe(81);
      // The previous page's last publication has the same number as ours.
      notify(1, 81);
      expect(connection.taken()).toBeNull();
      expect(ipc.bind).not.toHaveBeenCalled();
    }
    notify(page, set.seq);
    expect(await pending).toMatchObject({ ok: true, value: { scope: "new" } });
    expect(ipc.discover).toHaveBeenCalledExactlyOnceWith("owner", {
      project: project.id, instance: project.instance, assignedAt: set.projects[project.id].assignedAt, team: null, folderId: "root",
    }, 1);
  } finally {
    git.revoke();
    connection.dispose();
    facts.dispose();
  }
});
