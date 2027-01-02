import { isJsonRecord } from "@keepdeck/plugin-api";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createJournalPersistence } from "./journalPersistence";
import { draftActions } from "./deckActions";
import type { DeckLoad } from "../domain/lifecycle";
import { createProjectInstance } from "../domain/projectInstance";
import { createDeckStore } from "./deckStore";
import { createDeckPersistence } from "./deckPersistence";

const ipc = vi.hoisted(() => ({
  appendJournal: vi.fn<(request: unknown) => Promise<void>>(),
  loadJournal: vi.fn<() => Promise<string[]>>(),
  pruneJournal: vi.fn<(request: unknown) => Promise<number>>(),
  loadDeckState: vi.fn<() => Promise<string | null>>(),
  saveDeckState: vi.fn<(request: unknown) => Promise<void>>(),
  quarantineDeckState: vi.fn<() => Promise<void>>(),
}));
vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
  invoke(command: string, request: unknown) {
    switch (command) {
      case "deck_state_load": return ipc.loadDeckState();
      case "deck_state_save": return ipc.saveDeckState(request);
      case "deck_state_quarantine": return ipc.quarantineDeckState();
      case "journal_load": return ipc.loadJournal();
      case "journal_append": return ipc.appendJournal(request);
      case "journal_prune": return ipc.pruneJournal(request);
      case "settings_load": return Promise.resolve(null);
      case "plugin:log|log": return Promise.resolve();
      default: throw new Error(`Unexpected IPC command ${command}`);
    }
  },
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
/** A deck from before `projects`, its team standing outside every project
 * folder: 18, the released one, has no folders yet; 20 says so as no source. */
function beforeProjects(version: 18 | 20): string {
  return JSON.stringify({
    version,
    minVersion: version,
    activeId: "ws-1",
    workspaces: [
      {
        id: "ws-1",
        name: "web",
        ...(version === 18 ? { cwd: "/repo" } : { folders: [{ id: "root", path: "/repo" }] }),
        worktreeBaseDir: null,
        teams: [{ id: "team-1", name: "web", cwd: "/elsewhere", ...(version === 20 && { source: null }) }],
        panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead" }, ...(version === 20 && { start: { kind: "fixed", cwd: "/elsewhere" } }) }],
      },
    ],
  });
}
const NEWER = JSON.stringify({ version: 9_999, minVersion: 9_999, projects: [] });

/** The deck's handshake facts are read off what it loaded, and how. */
describe("the deck's boot snapshot and saved revisions", () => {
  let persistence: ReturnType<typeof createDeckPersistence> | null = null;
  const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

  beforeEach(() => {
    ipc.loadDeckState.mockReset();
    ipc.saveDeckState.mockReset();
    ipc.saveDeckState.mockResolvedValue(undefined);
    ipc.quarantineDeckState.mockReset();
    ipc.quarantineDeckState.mockResolvedValue(undefined);
    ipc.loadJournal.mockReset().mockResolvedValue([]);
    ipc.pruneJournal.mockReset();
  });
  afterEach(() => {
    persistence?.dispose();
    persistence = null;
    vi.useRealTimers();
  });

  async function loadedAs(file: () => Promise<string | null>): Promise<DeckLoad | null> {
    ipc.loadDeckState.mockImplementation(file);
    persistence = createDeckPersistence(createDeckStore(), 1);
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

  it.each([18, 20] as const)("writes a revision %i deck in the current shape once, with no edit", async (version) => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(beforeProjects(version));
    const store = createDeckStore();
    persistence = createDeckPersistence(store, 1);
    await vi.runAllTimersAsync();
    // Since 20 a team with no source has been looked at already.
    expect(persistence.unverified()).toEqual(version === 18 ? ["team-1"] : []);
    // A deck with no pane starts is written from the host's plan.
    if (persistence.legacy()) {
      persistence.migrate({ revision: store.revision() + 1, sources: {}, starts: { "pane-1": { kind: "team" } } });
      await vi.runAllTimersAsync();
    }
    persistence.connected();
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
    const request = ipc.saveDeckState.mock.lastCall?.[0];
    if (!isJsonRecord(request) || typeof request.json !== "string") throw new Error("Missing the saved deck");
    expect(JSON.parse(request.json)).toMatchObject({
      version: 21,
      projects: [{
        id: "ws-1",
        folders: [{ id: "root", path: "/repo" }],
        teams: [{ id: "team-1", source: null }],
        panes: [{ id: "pane-1", start: { kind: "fixed", cwd: "/elsewhere" } }],
      }],
    });

    // What was written is its own baseline.
    persistence.dispose();
    ipc.loadDeckState.mockResolvedValue(request.json);
    persistence = createDeckPersistence(createDeckStore(), 2);
    await vi.runAllTimersAsync();
    persistence.connected();
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
  });

  it("waits for the new page to connect before writing its hydrated revision", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(STORED);
    const store = createDeckStore(undefined, undefined, 81);
    persistence = createDeckPersistence(store, 2);
    await vi.runAllTimersAsync();
    expect(persistence.getSnapshot().load).toBe("loaded");
    expect(store.revision()).toBeGreaterThan(81);
    expect(persistence.getSnapshot().waitingForHost).toBe(true);
    expect(ipc.saveDeckState).not.toHaveBeenCalled();
    persistence.connected();
    expect(persistence.getSnapshot().waitingForHost).toBe(false);
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).toHaveBeenCalledExactlyOnceWith({
      json: expect.any(String),
      page: 2,
      revision: store.revision(),
      seats: [{ project: "ws-1", team: "team-1", pane: "pane-1", uuid: null }],
    });
  });

  it("names the revision of every snapshot it got on disk, and none it did not", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(STORED);
    const store = createDeckStore();
    const saved = vi.fn<(revision: number) => void>();
    persistence = createDeckPersistence(store, 1, () => {}, saved);
    persistence.connected();
    await vi.runAllTimersAsync();
    expect(saved).toHaveBeenLastCalledWith(store.revision());

    ipc.saveDeckState.mockRejectedValueOnce(new Error("disk full"));
    store.dispatch({ type: "renamePane", projectId: "ws-1", paneId: "pane-1", name: "api" });
    const changed = store.revision();
    saved.mockClear();
    await vi.runOnlyPendingTimersAsync();
    expect(saved).not.toHaveBeenCalled();
    expect(persistence.getSnapshot().failedRevision).toBe(changed);
    await vi.runAllTimersAsync();
    expect(saved).toHaveBeenCalledWith(changed);
    expect(persistence.getSnapshot().failedRevision).toBeNull();
  });

  it("retries the latest deck after a named failure without overlapping writes", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(STORED);
    const store = createDeckStore();
    const actions = draftActions(store);
    const saved = vi.fn<(revision: number) => void>();
    const owner = createDeckPersistence(store, 1, () => {}, saved);
    persistence = owner;
    owner.connected();
    await vi.runAllTimersAsync();
    ipc.saveDeckState.mockClear();
    saved.mockClear();

    const failures: (number | null)[] = [];
    owner.subscribe(() => failures.push(owner.getSnapshot().failedRevision));
    let rejectWrite!: (error: Error) => void;
    ipc.saveDeckState.mockImplementationOnce(() => new Promise<void>((_, reject) => { rejectWrite = reject; }));
    actions.renamePane("ws-1", "pane-1", "api");
    const failed = store.revision();
    await vi.runOnlyPendingTimersAsync();
    expect(ipc.saveDeckState.mock.lastCall?.[0]).toMatchObject({ revision: failed });
    expect(owner.getSnapshot().failedRevision).toBeNull();

    actions.renamePane("ws-1", "pane-1", "current");
    const current = store.revision();
    rejectWrite(new Error("disk full"));
    await Promise.resolve();
    expect(failures).toEqual([failed]);
    expect(saved).not.toHaveBeenCalled();
    owner.retrySave(current);
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);

    let land!: () => void;
    ipc.saveDeckState.mockImplementationOnce(() => new Promise<void>((resolve) => { land = resolve; }));
    owner.retrySave(failed);
    expect(ipc.saveDeckState.mock.lastCall?.[0]).toMatchObject({ revision: current, json: expect.stringContaining('"name":"current"') });
    owner.retrySave(failed);
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(2);
    expect(saved).not.toHaveBeenCalled();
    expect(failures).toEqual([failed]);

    land();
    await Promise.resolve();
    expect(saved).toHaveBeenCalledExactlyOnceWith(current);
    expect(failures).toEqual([failed, null]);
    owner.retrySave(failed);
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(2);
  });

  it("names a revision that writes nothing new on disk as it stands — none waits for a save that never comes", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(STORED);
    const store = createDeckStore();
    const saved = vi.fn<(revision: number) => void>();
    persistence = createDeckPersistence(store, 1, () => {}, saved);
    persistence.connected();
    await vi.runAllTimersAsync();
    ipc.saveDeckState.mockClear();
    saved.mockClear();

    store.dispatch({ type: "requestPanesWake", projectId: "ws-1", paneIds: ["pane-1"] });
    expect(saved).toHaveBeenLastCalledWith(store.revision());
    store.dispatch({ type: "suspendPanes", projectId: "ws-1", paneIds: ["pane-1"], at: "2026-11-21T00:00:00.000Z" });
    expect(store.getSnapshot().projects[0].panes[0].idle?.reason).toBe("suspended");
    expect(saved).toHaveBeenLastCalledWith(store.revision());
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).not.toHaveBeenCalled();

    ipc.saveDeckState.mockRejectedValueOnce(new Error("disk full"));
    const actions = draftActions(store);
    actions.renamePane("ws-1", "pane-1", "api");
    const failed = store.revision();
    await vi.runOnlyPendingTimersAsync();
    expect(persistence.getSnapshot().failedRevision).toBe(failed);
    actions.renamePane("ws-1", "pane-1", "");
    expect(saved).toHaveBeenLastCalledWith(store.revision());
    expect(persistence.getSnapshot().failedRevision).toBeNull();
    persistence.retrySave(failed);
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
  });

  it("names a revision that came while a save was out, writing nothing past it, once that save lands", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(STORED);
    const store = createDeckStore();
    const saved = vi.fn<(revision: number) => void>();
    persistence = createDeckPersistence(store, 1, () => {}, saved);
    persistence.connected();
    await vi.runAllTimersAsync();
    ipc.saveDeckState.mockClear();
    saved.mockClear();

    // A pause while a binding is being saved belongs to that same snapshot.
    store.dispatch({ type: "requestPanesWake", projectId: "ws-1", paneIds: ["pane-1"] });
    store.dispatch({ type: "clearPaneIdle", projectId: "ws-1", paneId: "pane-1" });
    saved.mockClear();
    let land = () => {};
    ipc.saveDeckState.mockImplementationOnce(() => new Promise<void>((resolve) => (land = resolve)));
    const at = "2026-11-21T00:00:00.000Z";
    store.dispatch({ type: "setPaneSession", projectId: "ws-1", paneId: "pane-1", session: { id: "s-1", boundAt: at }, at });
    const bound = store.revision();
    store.dispatch({ type: "suspendPanes", projectId: "ws-1", paneIds: ["pane-1"], at });
    expect(store.revision()).toBeGreaterThan(bound);
    expect(saved).not.toHaveBeenCalled();

    land();
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).toHaveBeenCalledTimes(1);
    expect(saved).toHaveBeenLastCalledWith(store.revision());
  });

  it("keeps the last pane on disk until its session binding survives a failed append", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue(STORED);
    ipc.appendJournal.mockRejectedValueOnce(new Error("disk full")).mockResolvedValue(undefined);
    const store = createDeckStore();
    const actions = draftActions(store);
    const saved = vi.fn<(revision: number) => void>();
    persistence = createDeckPersistence(store, 1, () => {}, saved);
    const journal = createJournalPersistence(store, persistence);
    try {
      persistence.connected();
      await vi.runAllTimersAsync();
      actions.setPaneSession("ws-1", "pane-1", { id: "s-1", boundAt: "2026-11-21T00:00:00.000Z" });
      actions.closeAgent("ws-1", "pane-1");
      const closed = store.revision();
      await vi.advanceTimersByTimeAsync(0);
      expect(store.getSnapshot().journal.tail[0].e).toBe("bound");
      expect(ipc.saveDeckState.mock.lastCall?.[0]).toMatchObject({ json: expect.stringContaining('"s-1"') });
      expect(saved.mock.lastCall?.[0]).toBeLessThan(closed);
      await vi.runAllTimersAsync();
      expect(store.getSnapshot().journal.tail).toEqual([]);
      expect(ipc.saveDeckState.mock.lastCall?.[0]).toMatchObject({ json: expect.stringContaining('"panes":[]') });
      expect(saved.mock.lastCall?.[0]).toBeGreaterThanOrEqual(closed);
    } finally {
      journal.dispose();
    }
  });

  it("recovers a failed close on restart and waits for a new close to be saved", async () => {
    vi.useFakeTimers();
    const record = JSON.stringify({
      e: "record", v: 1, projectId: "ws-1",
      record: { agent: "claude", sessionId: "history", state: "closed", cwd: "/repo", boundAt: "1", endedAt: "2" },
    });
    const lines = [record];
    ipc.loadDeckState.mockResolvedValue(STORED);
    ipc.loadJournal.mockImplementation(async () => [...lines]);
    ipc.appendJournal.mockReset().mockImplementation(async (request) => {
      if (!isJsonRecord(request) || !Array.isArray(request.lines)) throw new Error("Missing journal lines");
      for (const line of request.lines) {
        if (typeof line !== "string") throw new Error("Invalid journal line");
        lines.push(line);
      }
    });
    const store = createDeckStore();
    const owner = persistence = createDeckPersistence(store, 1);
    const journal = createJournalPersistence(store, owner);
    try {
      owner.connected();
      await vi.runAllTimersAsync();
      ipc.saveDeckState.mockClear().mockRejectedValueOnce(new Error("disk full"));
      draftActions(store).closeProject("ws-1");
      expect(ipc.saveDeckState).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(0);
      expect(lines).toEqual([record, expect.stringContaining('"projectClosing"')]);
      expect(owner.getSnapshot().failedRevision).not.toBeNull();
      expect(ipc.pruneJournal).not.toHaveBeenCalled();

      journal.dispose();
      owner.dispose();
      const restored = createDeckStore();
      const restoredOwner = createDeckPersistence(restored, 2);
      const restoredJournal = createJournalPersistence(restored, restoredOwner);
      try {
        restoredOwner.connected();
        await vi.advanceTimersByTimeAsync(0);
        expect(restoredJournal.current().records["ws-1"]).toMatchObject([{ sessionId: "history" }]);
        expect(ipc.pruneJournal).not.toHaveBeenCalled();

        let finish!: (count: number) => void;
        ipc.pruneJournal.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
        draftActions(restored).closeProject("ws-1");
        await vi.runAllTimersAsync();
        expect(restoredOwner.getSnapshot().savedProjects?.has("ws-1")).toBe(false);
        const close = { kind: "close", project: "ws-1" };
        expect(lines).toEqual([record, expect.stringContaining('"projectClosing"'), expect.stringContaining('"projectClosing"')]);
        expect(ipc.pruneJournal).toHaveBeenCalledExactlyOnceWith({
          expected: lines, decoded: [{ kind: "history", project: "ws-1" }, close, close], eligible: ["ws-1"],
        });
        expect(restoredJournal.current().journalLines).toBeNull();
        finish(0);
        await vi.advanceTimersByTimeAsync(0);
        expect(restoredJournal.current().journalLines).toBe(0);
      } finally {
        restoredJournal.dispose();
        restoredOwner.dispose();
      }
    } finally {
      journal.dispose();
    }
  });

  it("parks a deck whose unreadable file could not be set aside, as a failed read is, and writes nothing over it", async () => {
    vi.useFakeTimers();
    ipc.loadDeckState.mockResolvedValue("not json");
    ipc.quarantineDeckState.mockRejectedValue(new Error("the disk said no"));
    const store = createDeckStore();
    persistence = createDeckPersistence(store, 1);
    persistence.connected();
    await vi.runAllTimersAsync();
    expect(persistence.getSnapshot()).toMatchObject({ restoring: false, waitingForHost: false, frozen: { kind: "unreadable" }, load: "quarantineFailed" });

    store.dispatch({
      type: "createProject",
      project: { id: "ws-2", instance: createProjectInstance(), name: "api", folders: [{ id: "root", path: "/api" }], worktreeBaseDir: null, panes: [] },
      at: "2026-01-01T00:00:00.000Z",
    });
    await vi.runAllTimersAsync();
    expect(ipc.saveDeckState).not.toHaveBeenCalled();
  });
});
