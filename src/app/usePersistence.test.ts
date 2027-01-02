// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DECK_MIN_READER, DECK_STATE_VERSION } from "../domain/migrations";
import { createProjectInstance } from "../domain/projectInstance";
import type { Deck } from "./useDeck";
import { useDeck } from "./useDeck";
import { draftActions, type AllDeckActions } from "./deckActions";
import { createDeckStore } from "./deckStore";
import {
  createDeckPersistence,
  type DeckPersistence,
} from "./deckPersistence";
import { usePersistence } from "./usePersistence";
import { present } from "@keepdeck/plugin-api/testing";

const ipc = vi.hoisted(() => ({
  loadDeckState: vi.fn<() => Promise<string | null>>(),
  saveDeckState: vi.fn<(json: string) => Promise<void>>(() => Promise.resolve()),
  quarantineDeckState: vi.fn<() => Promise<void>>(() => Promise.resolve()),
}));
vi.mock("../ipc/state", () => ipc);

vi.mock("./settingsManager", () => ({ initSettings: () => Promise.resolve() }));

const STORED = JSON.stringify({
  version: 11,
  minVersion: 11,
  activeId: "ws-1",
  focusByWs: {},
  selectByWs: {},
  workspaces: [
    {
      id: "ws-1",
      name: "restored",
      cwd: "/repo",
      worktreeBaseDir: null,
      teams: [{ id: "team-1", name: "restored", cwd: "/repo" }],
      panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead" } }],
    },
  ],
});
/** A new agent on STORED's team. */
const NEW_AGENT = { id: "pane-9", agentType: "codex", team: { roleId: null, teamId: "team-1", role: "impl-1" } };

let deck: Deck;
/** Every transition of the deck over the probe's store — those that move
 * a frame's key included, which the app writes through its two writers. */
let transitions: AllDeckActions;
let persistence: DeckPersistence;
let restoring: boolean;
let frozen: ReturnType<typeof usePersistence>["frozen"];

function Probe() {
  const [owners] = useState(() => {
    const store = createDeckStore();
    return { store, persistence: createDeckPersistence(store, 1) };
  });
  const { store } = owners;
  persistence = owners.persistence;
  deck = useDeck(store);
  transitions = draftActions(store);
  ({ restoring, frozen } = usePersistence(persistence));
  return null;
}

describe("usePersistence", () => {
  let root: Root;

  beforeEach(() => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockReset();
    ipc.saveDeckState.mockClear();
    ipc.quarantineDeckState.mockClear();
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
  });

  afterEach(() => {
    act(() => root.unmount());
    persistence.dispose();
    vi.useRealTimers();
  });

  const mount = async () => {
    await act(async () => root.render(createElement(Probe)));
    // Connecting publishes to the hook in the same call.
    act(() => persistence.connected());
    // Let the load promise chain settle inside act.
    await act(async () => {});
  };

  it("restores the stored deck (panes idle) and only then allows saves", async () => {
    ipc.loadDeckState.mockResolvedValue(STORED);
    await mount();

    expect(restoring).toBe(false);
    expect(deck.projects.map((w) => w.id)).toEqual(["ws-1"]);
    expect(deck.projects[0].panes[0].idle).toEqual({ reason: "parked" });

    // The post-hydrate save is debounced and writes the normalized document.
    await act(async () => vi.runOnlyPendingTimers());
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
    expect(JSON.parse(ipc.saveDeckState.mock.calls[0][0]).activeId).toBe("ws-1");
  });

  it("retries the frozen migration before connection and reopens its recorded start without a second write", async () => {
    let disk = STORED;
    ipc.loadDeckState.mockImplementation(async () => disk);
    ipc.saveDeckState.mockRejectedValueOnce(new Error("disk full")).mockImplementationOnce(async json => {
      disk = json;
      // The write landed but its reply never reached the page.
      return new Promise<void>(() => {});
    });
    async function open(page: number) {
      const store = createDeckStore();
      const owner = createDeckPersistence(store, page);
      await new Promise<void>(resolve => owner.subscribe(() => {
        if (owner.getSnapshot().load) resolve();
      }));
      return { store, owner };
    }
    const first = await open(1);
    persistence = first.owner;
    const start = { kind: "fixed", cwd: "/unavailable", branch: "old" } as const;
    const plan = { revision: first.store.revision() + 1, sources: { "team-1": { folderId: "root" } }, starts: { "pane-1": start } };
    first.owner.migrate(plan);
    first.owner.migrate(plan);
    await vi.advanceTimersByTimeAsync(0);
    expect(disk).toBe(STORED);
    expect(first.owner.getSnapshot().waitingForHost).toBe(true);
    await vi.runOnlyPendingTimersAsync();
    expect(JSON.parse(disk)).toMatchObject({ version: DECK_STATE_VERSION, minVersion: DECK_MIN_READER });
    first.owner.connected();
    first.owner.dispose();

    const second = await open(2);
    second.owner.connected();
    await vi.runOnlyPendingTimersAsync();
    const [project] = second.store.getSnapshot().projects;
    expect(project.folders).toEqual([{ id: "root", path: "/repo" }]);
    expect(project.panes[0].start).toEqual(start);
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(2);
    second.owner.dispose();

    disk = disk.replace('"folderId":"root"', '"folderId":"missing"');
    const damaged = await open(3);
    expect(damaged.owner.getSnapshot().frozen).toEqual({ kind: "unreadable" });
    expect(ipc.quarantineDeckState).not.toHaveBeenCalled();
    damaged.owner.dispose();
  });

  it("sends the seats of the same serialized revision, including unassigned panes", async () => {
    const stored = JSON.parse(STORED);
    const uuid = "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f";
    const panes = stored.workspaces[0].panes;
    panes[0].team.assignmentUuid = uuid;
    panes.push({ id: "pane-2", agentType: "codex", team: { teamId: "team-1", role: "member" } });
    ipc.loadDeckState.mockResolvedValue(JSON.stringify(stored));
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    expect(ipc.saveDeckState).toHaveBeenCalledWith(
      expect.stringContaining(uuid), 1, expect.any(Number),
      [
        { pane: "pane-1", project: "ws-1", team: "team-1", uuid },
        { pane: "pane-2", project: "ws-1", team: "team-1", uuid: null },
      ],
    );
  });

  it("NEVER saves while the load is still pending — the store must not be wiped", async () => {
    let resolveLoad!: (json: string | null) => void;
    ipc.loadDeckState.mockReturnValue(
      new Promise((resolve) => {
        resolveLoad = resolve;
      }),
    );
    await mount();

    // A user-driven change arrives before the load resolves.
    act(() =>
      deck.createProject({
        id: "ws-9",
        instance: createProjectInstance(),
        name: "early",
        folders: [{ id: "root", path: "/x" }],
        worktreeBaseDir: null,
        panes: [],
      }),
    );
    await act(async () => vi.runOnlyPendingTimers());
    expect(ipc.saveDeckState).not.toHaveBeenCalled(); // the invariant

    // Once the (empty) load settles, the change made DURING the load is
    // picked up and saved — nothing is lost, just deferred.
    await act(async () => resolveLoad(null));
    await act(async () => vi.runOnlyPendingTimers());
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
    expect(
      JSON.parse(ipc.saveDeckState.mock.calls[0][0]).projects.map(
        (w: { id: string }) => w.id,
      ),
    ).toEqual(["ws-9"]);
  });

  it("saves a structural change IMMEDIATELY — a new pane must never be lost", async () => {
    ipc.loadDeckState.mockResolvedValue(STORED);
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    ipc.saveDeckState.mockClear(); // drop the boot save

    act(() =>
      transitions.addAgentPane("ws-1", NEW_AGENT),
    );
    // No timer advance: the save must not wait for any debounce.
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
    const saved = JSON.parse(ipc.saveDeckState.mock.calls[0][0]);
    expect(saved.projects[0].panes.map((p: { id: string }) => p.id)).toEqual([
      "pane-1",
      "pane-9",
    ]);
  });

  it("keeps a pause in memory while an unrelated title change waits for the debounce", async () => {
    ipc.loadDeckState.mockResolvedValue(STORED);
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    ipc.saveDeckState.mockClear();

    act(() => {
      transitions.requestPanesWake("ws-1", ["pane-1"]);
      deck.clearPaneIdle("ws-1", "pane-1");
      deck.setPaneAutoTitle("ws-1", "pane-1", "fixing auth");
      deck.suspendPanes("ws-1", ["pane-1"]);
    });
    expect(deck.projects[0].panes[0].idle?.reason).toBe("suspended");
    expect(ipc.saveDeckState).not.toHaveBeenCalled();

    await act(async () => vi.runOnlyPendingTimers());
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
    const pane = JSON.parse(ipc.saveDeckState.mock.calls[0][0]).projects[0].panes[0];
    expect(pane.autoTitle).toBe("fixing auth");
    expect(pane.idle).toBeUndefined();

    act(() => transitions.requestPanesWake("ws-1", ["pane-1"]));
    expect(deck.projects[0].panes[0].idle).toMatchObject({ reason: "waking", origin: "manual" });
    await act(async () => vi.runOnlyPendingTimers());
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
  });

  it("a session binding saves IMMEDIATELY — quit must not lose it", async () => {
    // ⌘Q is a native menu role that never reaches the webview, so a binding
    // riding the debounce would vanish with it — and next launch would
    // resume the directory's newest session, possibly someone else's
    // conversation.
    ipc.loadDeckState.mockResolvedValue(STORED);
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    ipc.saveDeckState.mockClear(); // drop the boot save

    act(() =>
      deck.setPaneSession("ws-1", "pane-1", { id: "s-1", boundAt: "t" }),
    );
    // No timer advance: the save must not wait for any debounce.
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
    const saved = JSON.parse(ipc.saveDeckState.mock.calls[0][0]);
    expect(saved.projects[0].panes[0].session.id).toBe("s-1");
  });

  it("every archive marker transition saves IMMEDIATELY — a quit must not run an archived project", async () => {
    // Put away, settled, brought back: each is a promise about what runs on
    // the next launch, and none of them may wait for the debounce.
    ipc.loadDeckState.mockResolvedValue(STORED);
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    const savedNow = () => {
      expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
      const saved = JSON.parse(ipc.saveDeckState.mock.calls[0][0]);
      ipc.saveDeckState.mockClear();
      return saved.projects[0].archived;
    };
    ipc.saveDeckState.mockClear();

    act(() => deck.archiveProject("ws-1", ["pane-1"]));
    await act(async () => {}); // the save in flight settles
    expect(savedNow()).toMatchObject({ phase: "archiving" });

    act(() => deck.settleArchive("ws-1", { reaps: ["pane-1"], disarm: false }));
    await act(async () => {});
    expect(savedNow()).toMatchObject({ phase: "archived", warnings: { reaps: ["pane-1"] } });

    act(() => deck.restoreProject("ws-1"));
    await act(async () => {});
    expect(savedNow()).toBeUndefined();
  });

  it("cosmetic churn cannot starve the save past the max wait", async () => {
    ipc.loadDeckState.mockResolvedValue(STORED);
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    ipc.saveDeckState.mockClear();

    // A busy TUI retitling itself every 400 ms reschedules a plain debounce
    // forever — the maxWait cap must force a save within ~2 s anyway.
    for (let i = 0; i < 6; i++) {
      act(() => deck.setPaneAutoTitle("ws-1", "pane-1", `✳ thinking ${i}`));
      await act(async () => vi.advanceTimersByTime(400));
    }
    expect(ipc.saveDeckState).toHaveBeenCalled();
    const calls = ipc.saveDeckState.mock.calls;
    const saved = JSON.parse(calls[calls.length - 1][0]);
    expect(saved.projects[0].panes[0].autoTitle).toMatch(/✳ thinking/);
  });

  it("a FAILED save stays dirty and is retried — never marked saved", async () => {
    // Advancing the saved-refs before the IPC resolves marks a failed write
    // as done; the guard then suppresses every retry and the last pre-quit
    // change is silently lost.
    ipc.loadDeckState.mockResolvedValue(STORED);
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    ipc.saveDeckState.mockClear();

    ipc.saveDeckState.mockRejectedValueOnce(new Error("disk full"));
    act(() =>
      transitions.addAgentPane("ws-1", NEW_AGENT),
    );
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1); // the failed attempt
    await act(async () => {}); // let the rejection settle → retry scheduled

    await act(async () => vi.advanceTimersByTime(500));
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(2); // retried
    const saved = JSON.parse(ipc.saveDeckState.mock.calls[1][0]);
    expect(saved.projects[0].panes.map((p: { id: string }) => p.id)).toEqual([
      "pane-1",
      "pane-9",
    ]);

    // The retry succeeded → clean; nothing keeps re-saving.
    await act(async () => vi.advanceTimersByTime(5_000));
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(2);
  });

  it("a change landing during an in-flight save is saved right after it", async () => {
    ipc.loadDeckState.mockResolvedValue(STORED);
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    ipc.saveDeckState.mockClear();

    let resolveSave!: () => void;
    ipc.saveDeckState.mockReturnValueOnce(
      new Promise<void>((resolve) => {
        resolveSave = resolve;
      }),
    );
    act(() =>
      transitions.addAgentPane("ws-1", NEW_AGENT),
    );
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1); // in flight

    // A binding lands while the save is still round-tripping.
    act(() =>
      deck.setPaneSession("ws-1", "pane-9", { id: "s-9", boundAt: "t" }),
    );
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1); // no overlap

    await act(async () => resolveSave());
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(2); // follow-up save
    const saved = JSON.parse(ipc.saveDeckState.mock.calls[1][0]);
    expect(saved.projects[0].panes[1].session.id).toBe("s-9");
  });

  it("quarantines an unusable document and starts empty", async () => {
    ipc.loadDeckState.mockResolvedValue("{corrupt");
    await mount();

    expect(ipc.quarantineDeckState).toHaveBeenCalledTimes(1);
    expect(restoring).toBe(false);
    expect(deck.projects).toEqual([]);
  });

  it("PARKS when the read itself fails — an empty deck must not land on a good file", async () => {
    // A rejecting read is not an unusable document: the file is probably
    // intact and we have no idea what is in it, so there is nothing to
    // condemn and nothing to quarantine. Starting empty is fine; SAVING that
    // empty deck is how a transient IPC hiccup at boot costs every project
    // the user has — the first render would flush right over it.
    ipc.loadDeckState.mockRejectedValue(new Error("backend not ready"));
    await mount();

    expect(restoring).toBe(false);
    expect(deck.projects).toEqual([]);
    expect(ipc.quarantineDeckState).not.toHaveBeenCalled();
    expect(ipc.saveDeckState).not.toHaveBeenCalled();
    // The park has to be VISIBLE, not just a ref inside this hook. `frozen`
    // is what gates the journal hydrate and the skills prune in App — both
    // of which would otherwise run against a deck that is empty only because
    // the read failed, and delete a session history and a skills tree that
    // are perfectly intact on disk.
    expect(frozen).toEqual({ kind: "unreadable" });

    // And it stays parked: a later change must not reach disk either.
    act(() =>
      deck.createProject({
        id: "ws-9",
        instance: createProjectInstance(),
        name: "unsaved",
        folders: [{ id: "root", path: "/repo" }],
        worktreeBaseDir: null,
        teams: [{ id: "team-9", name: "unsaved", location: { kind: "attached", cwd: "/repo" } }],
        panes: [{ id: "pane-9", agentType: "claude", team: { roleId: null, teamId: "team-9", role: "lead" } }],
      }),
    );
    await act(async () => vi.runOnlyPendingTimers());
    expect(ipc.saveDeckState).not.toHaveBeenCalled();
  });

  it("PARKS on a deck above the compatibility floor: untouched, never saved over", async () => {
    ipc.loadDeckState.mockResolvedValue(
      JSON.stringify({ version: 99, minVersion: 99, projects: [] }),
    );
    await mount();

    // The two parks are told apart by `kind`: the banner names the revision
    // for this one, and has nothing truthful to say about the other.
    expect(frozen).toEqual({ kind: "newer-build", version: 99, minVersion: 99 });
    // Parked ≠ corrupt: the file is NOT quarantined — it must survive us.
    expect(ipc.quarantineDeckState).not.toHaveBeenCalled();
    expect(deck.projects).toEqual([]);

    // Whatever the user does in the parked session, nothing reaches disk.
    act(() =>
      deck.createProject({
        id: "ws-9",
        instance: createProjectInstance(),
        name: "doomed",
        folders: [{ id: "root", path: "/x" }],
        worktreeBaseDir: null,
        panes: [],
      }),
    );
    await act(async () => vi.advanceTimersByTime(10_000));
    expect(ipc.saveDeckState).not.toHaveBeenCalled();
  });

  it("reads a NEWER deck whose floor admits us, preserving its unknown fields", async () => {
    ipc.loadDeckState.mockResolvedValue(
      JSON.stringify({
        version: 99,
        minVersion: 1,
        activeId: "ws-1",
        focusByWs: {},
        selectByWs: {},
        futureTopLevel: { theyKnow: true },
        projects: [
          {
            id: "ws-1",
            name: "restored",
            worktreeBaseDir: null,
            folders: [{ id: "root", path: "/repo" }],
            futureProjectField: 7,
            teams: [{ id: "team-1", name: "restored", cwd: "/repo", source: { folderId: "root" } }],
            panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead" }, start: { kind: "fixed", cwd: "/repo" }, futurePaneField: "x" }],
          },
        ],
      }),
    );
    await mount();

    expect(frozen).toBeNull();
    expect(deck.projects.map((w) => w.id)).toEqual(["ws-1"]);

    // The next edit round-trips the future fields verbatim.
    act(() => transitions.addAgentPane("ws-1", NEW_AGENT));
    await act(async () => vi.runOnlyPendingTimers());
    const saved = JSON.parse(
      ipc.saveDeckState.mock.calls[ipc.saveDeckState.mock.calls.length - 1][0],
    );
    expect(saved.futureTopLevel).toEqual({ theyKnow: true });
    expect(saved.projects[0].futureProjectField).toBe(7);
    expect(saved.projects[0].panes[0].futurePaneField).toBe("x");
  });

  it("keeps the floor a NEWER deck declared across its saves and the next launch, whatever this build would write", async () => {
    // A revision after this one may shut out builds before it for a reason
    // this build cannot see: its file must not open to them by our saves —
    // this launch's, or the next one's, which reads what this one wrote.
    const { workspaces: projects, ...rest } = JSON.parse(STORED);
    const future = { ...rest, projects };
    future.projects[0].folders = [{ id: "primary", path: "/repo" }];
    future.projects[0].teams[0].source = { folderId: "primary" };
    future.projects[0].panes[0].start = { kind: "fixed", cwd: "/repo" };
    ipc.loadDeckState.mockResolvedValue(JSON.stringify({ ...future, version: 99, minVersion: 16 }));
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    act(() => transitions.addAgentPane("ws-1", NEW_AGENT));
    await act(async () => vi.runOnlyPendingTimers());
    const first: string = ipc.saveDeckState.mock.calls[ipc.saveDeckState.mock.calls.length - 1][0];
    const expected = {
      version: DECK_STATE_VERSION,
      minVersion: DECK_MIN_READER,
      newer: { version: 99, minVersion: 16 },
    };
    expect(JSON.parse(first)).toMatchObject(expected);

    act(() => root.unmount());
    persistence.dispose();
    ipc.loadDeckState.mockResolvedValue(first);
    root = createRoot(present(document.getElementById("host"), "the host element"));
    await mount();
    await act(async () => vi.runOnlyPendingTimers());
    act(() => transitions.addAgentPane("ws-1", { ...NEW_AGENT, id: "pane-10" }));
    await act(async () => vi.runOnlyPendingTimers());
    const second = JSON.parse(ipc.saveDeckState.mock.calls[ipc.saveDeckState.mock.calls.length - 1][0]);
    expect(second.projects[0].panes).toHaveLength(3);
    expect(second).toMatchObject(expected);
  });

  it("starts empty on first run (no stored state, nothing quarantined)", async () => {
    ipc.loadDeckState.mockResolvedValue(null);
    await mount();

    expect(restoring).toBe(false);
    expect(deck.projects).toEqual([]);
    expect(ipc.quarantineDeckState).not.toHaveBeenCalled();
  });
});
