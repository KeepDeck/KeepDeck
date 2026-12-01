import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DeckNotice } from "../domain/deck";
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

/** A deck a build from before September 2026 wrote: v10, panes carrying
 * their own directories — older than this build reads. */
const V10 = JSON.stringify({
  version: 10,
  minVersion: 1,
  activeId: "ws-1",
  workspaces: [
    {
      id: "ws-1",
      name: "web",
      cwd: "/repo",
      worktreeBaseDir: null,
      panes: [{ id: "pane-1", agentType: "claude", cwd: "/wt/1", team: { name: "api", role: "lead" } }],
    },
  ],
});

/** The same deck as the oldest revision this build reads writes it. */
const V11 = JSON.stringify({
  version: 11,
  minVersion: 11,
  activeId: "ws-1",
  workspaces: [
    {
      id: "ws-1",
      name: "web",
      cwd: "/repo",
      worktreeBaseDir: null,
      teams: [{ id: "team-1", name: "api", cwd: "/wt/1" }],
      panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead" } }],
    },
  ],
});

describe("createDeckPersistence — what the person is told about the stored deck", () => {
  let persistence: DeckPersistence | null = null;
  const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

  beforeEach(() => {
    ipc.loadDeckState.mockReset();
    ipc.quarantineDeckState.mockReset();
    ipc.quarantineDeckState.mockResolvedValue(undefined);
  });
  afterEach(() => {
    persistence?.dispose();
    persistence = null;
  });

  it("sets a too-old deck aside and hands over why, as a code, once it is set aside", async () => {
    ipc.loadDeckState.mockResolvedValue(V10);
    const heard = vi.fn<(notice: DeckNotice) => void>();
    persistence = createDeckPersistence(createDeckStore(), heard);
    await settled();
    await settled();
    expect(ipc.quarantineDeckState).toHaveBeenCalledTimes(1);
    expect(heard).toHaveBeenCalledTimes(1);
    expect(heard).toHaveBeenCalledWith({ kind: "tooOld", version: 10 });
    expect(persistence.getSnapshot().load).toBe("quarantined");
  });

  it("says nothing for a deck it reads", async () => {
    ipc.loadDeckState.mockResolvedValue(V11);
    const heard = vi.fn<(notice: DeckNotice) => void>();
    persistence = createDeckPersistence(createDeckStore(), heard);
    await settled();
    await settled();
    expect(heard).not.toHaveBeenCalled();
    expect(ipc.quarantineDeckState).not.toHaveBeenCalled();
  });

  it("promises nothing when the too-old file could not be set aside — the deck parks instead", async () => {
    ipc.loadDeckState.mockResolvedValue(V10);
    ipc.quarantineDeckState.mockRejectedValue(new Error("read-only disk"));
    const heard = vi.fn<(notice: DeckNotice) => void>();
    persistence = createDeckPersistence(createDeckStore(), heard);
    await settled();
    await settled();
    expect(heard).not.toHaveBeenCalled();
    expect(persistence.getSnapshot().frozen).toEqual({ kind: "unreadable" });
  });
});
