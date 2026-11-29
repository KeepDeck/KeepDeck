import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DeckLoad } from "../domain/lifecycle";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { createDeckStore } from "./deckStore";
import { createDeckPersistence, type DeckPersistence } from "./deckPersistence";

const ipc = vi.hoisted(() => ({
  loadDeckState: vi.fn<() => Promise<string | null>>(),
  saveDeckState: vi.fn<(json: string) => Promise<void>>(() => Promise.resolve()),
  quarantineDeckState: vi.fn<() => Promise<void>>(() => Promise.resolve()),
}));
vi.mock("../ipc/state", () => ipc);
vi.mock("./settingsManager", () => ({
  initSettings: () => Promise.resolve(),
  getSettings: () => ({ parkAgentsOnLaunch: false }),
}));

const STORED = JSON.stringify({
  version: 11,
  minVersion: 11,
  activeId: "ws-1",
  focusByWs: {},
  selectByWs: {},
  workspaces: [
    {
      id: "ws-1",
      name: "web",
      cwd: "/repo",
      worktreeBaseDir: null,
      teams: [{ id: "team-1", name: "web", cwd: "/repo" }],
      panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead" } }],
    },
  ],
});
const NEWER = JSON.stringify({ version: 9_999, minVersion: 9_999, workspaces: [] });

/** The deck's handshake facts are read off what it loaded, and how. */
describe("the deck's boot snapshot and saved revisions", () => {
  let persistence: DeckPersistence | null = null;
  const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

  beforeEach(() => {
    ipc.loadDeckState.mockReset();
    ipc.saveDeckState.mockReset();
    ipc.saveDeckState.mockResolvedValue(undefined);
    ipc.quarantineDeckState.mockReset();
    ipc.quarantineDeckState.mockResolvedValue(undefined);
  });
  afterEach(() => {
    persistence?.dispose();
    persistence = null;
    vi.useRealTimers();
  });

  async function loadedAs(file: () => Promise<string | null>): Promise<DeckLoad | null> {
    ipc.loadDeckState.mockImplementation(file);
    persistence = createDeckPersistence(createDeckStore());
    expect(persistence.getSnapshot().load).toBeNull();
    await settled();
    await settled();
    return persistence.getSnapshot().load;
  }

  it("says how the deck loaded, in each of the five ways", async () => {
    expect(await loadedAs(() => Promise.resolve(STORED))).toBe("loaded");
    persistence?.dispose();
    expect(await loadedAs(() => Promise.resolve(null))).toBe("loaded");
    persistence?.dispose();
    expect(await loadedAs(() => Promise.resolve("not json"))).toBe("quarantined");
    persistence?.dispose();
    ipc.quarantineDeckState.mockRejectedValue(new Error("read-only"));
    expect(await loadedAs(() => Promise.resolve("not json"))).toBe("quarantineFailed");
    persistence?.dispose();
    expect(await loadedAs(() => Promise.resolve(NEWER))).toBe("newer");
    persistence?.dispose();
    expect(await loadedAs(() => Promise.reject(new Error("EACCES")))).toBe("readFailed");
  });

  it("names the revision of every snapshot it got on disk, and none it did not", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(STORED);
    const store = createDeckStore();
    const saved = vi.fn<(revision: number) => void>();
    persistence = createDeckPersistence(store, () => {}, saved);
    await vi.runAllTimersAsync();
    expect(saved).toHaveBeenLastCalledWith(store.revision());

    ipc.saveDeckState.mockRejectedValueOnce(new Error("disk full"));
    store.dispatch({ type: "renamePane", wsId: "ws-1", paneId: "pane-1", name: "api" });
    const changed = store.revision();
    saved.mockClear();
    await vi.advanceTimersByTimeAsync(600);
    expect(saved).not.toHaveBeenCalled();
    await vi.runAllTimersAsync();
    expect(saved).toHaveBeenCalledWith(changed);
  });

  it("names a revision that writes nothing new on disk as it stands — none waits for a save that never comes", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(STORED);
    const store = createDeckStore();
    const saved = vi.fn<(revision: number) => void>();
    persistence = createDeckPersistence(store, () => {}, saved);
    await vi.runAllTimersAsync();
    ipc.saveDeckState.mockClear();
    saved.mockClear();

    // Parked is not a state the deck keeps: the file already says this deck.
    store.dispatch({ type: "parkPane", wsId: "ws-1", paneId: "pane-1" });
    const parked = store.revision();
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).not.toHaveBeenCalled();
    expect(saved).toHaveBeenLastCalledWith(parked);

  });

  it("names a revision that came while a save was out, writing nothing past it, once that save lands", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(
      JSON.stringify({
        ...JSON.parse(STORED),
        workspaces: [
          {
            id: "ws-1",
            name: "web",
            cwd: "/repo",
            worktreeBaseDir: null,
            teams: [{ id: "team-1", name: "web", cwd: "/repo" }],
            panes: [
              { id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead" } },
              { id: "pane-2", agentType: "claude", team: { teamId: "team-1", role: "impl-1" } },
            ],
          },
        ],
      }),
    );
    const store = createDeckStore();
    const saved = vi.fn<(revision: number) => void>();
    persistence = createDeckPersistence(store, () => {}, saved);
    await vi.runAllTimersAsync();
    ipc.saveDeckState.mockClear();
    saved.mockClear();

    // A suspend is written at once; while it is on its way, a pane parks —
    // nothing the file keeps.
    let land = () => {};
    ipc.saveDeckState.mockImplementationOnce(() => new Promise<void>((resolve) => (land = resolve)));
    store.dispatch({ type: "suspendPanes", wsId: "ws-1", paneIds: ["pane-1"], at: "2026-11-21T00:00:00.000Z" });
    const suspended = store.revision();
    store.dispatch({ type: "parkPane", wsId: "ws-1", paneId: "pane-2" });
    expect(store.revision()).toBeGreaterThan(suspended);
    expect(saved).not.toHaveBeenCalled();

    land();
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
    expect(saved).toHaveBeenLastCalledWith(store.revision());
  });

  it("parks a deck whose unreadable file could not be set aside, as a failed read is, and writes nothing over it", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue("not json");
    ipc.quarantineDeckState.mockRejectedValue(new Error("the disk said no"));
    const store = createDeckStore();
    persistence = createDeckPersistence(store);
    await vi.runAllTimersAsync();
    expect(persistence.getSnapshot()).toEqual({ restoring: false, frozen: { kind: "unreadable" }, load: "quarantineFailed" });

    store.dispatch({
      type: "createWorkspace",
      workspace: { id: "ws-2", instance: createWorkspaceInstance(), name: "api", cwd: "/api", worktreeBaseDir: null, panes: [] },
      at: "2026-01-01T00:00:00.000Z",
    });
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).not.toHaveBeenCalled();
  });
});
