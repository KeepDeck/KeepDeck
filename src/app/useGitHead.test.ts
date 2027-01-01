// @vitest-environment happy-dom
import { emptyJournal } from "../domain/journal";
import { act, createElement, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DeckState, GitPosition } from "../domain/deck";
import { paneBranch } from "../domain/deck";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import type { WorktreeHead } from "../ipc/worktree";
import type { Deck } from "./useDeck";
import { useDeck } from "./useDeck";
import { draftActions, type AllDeckActions } from "./deckActions";
import { createDeckStore } from "./deckStore";
import { useGitHead } from "./useGitHead";
import { present } from "@keepdeck/plugin-api/testing";

const ipc = vi.hoisted(() => ({
  onWorktreeHead: vi.fn(),
  watchWorktree: vi.fn(),
  unwatchWorktree: vi.fn(),
}));
vi.mock("../ipc/worktree", () => ({
  onWorktreeHead: ipc.onWorktreeHead,
  watchWorktree: ipc.watchWorktree,
  unwatchWorktree: ipc.unwatchWorktree,
}));

let deck: Deck;
/** Every transition of the deck over the probe's store — those that move
 * a frame's key included, which the app writes through its two writers. */
let transitions: AllDeckActions;
let heads: ReadonlyMap<string, GitPosition>;

function Probe() {
  // Fresh per mount (a bare call would rebuild it on every render).
  const [store] = useState(createDeckStore);
  deck = useDeck(store);
  transitions = draftActions(store);
  heads = useGitHead(deck);
  return null;
}

/** A deck with one owned worktree pane and one workspace-cwd pane. */
const restored = (): DeckState => ({
  workspaces: [
    {
      id: "ws-1",
      instance: createWorkspaceInstance(),
      name: "ws",
      folders: [{ id: "root", path: "/repo" }],
      worktreeBaseDir: null,
      teams: [
        { id: "team-1", name: "one", location: { kind: "attached", cwd: "/wt/one", branch: "kd/ws/1" } },
        { id: "team-r", name: "ws", location: { kind: "attached", cwd: "/repo" } },
      ],
      panes: [
        { id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
        { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-r", role: "lead" } },
      ],
    },
  ],
  activeId: "ws-1",
  recentTeams: [],
  journal: emptyJournal,
  viewByWs: {},
});

/** Let the listen→ready→watch effect chain settle. */
const settle = async () => {
  for (let i = 0; i < 4; i++) await act(async () => {});
};

describe("useGitHead", () => {
  let root: Root;
  // The subscribed event handler, captured from the hook's onWorktreeHead call.
  let emit: (head: WorktreeHead) => void;

  beforeEach(async () => {
    ipc.onWorktreeHead.mockReset().mockImplementation((handler) => {
      emit = handler;
      return Promise.resolve(() => {});
    });
    ipc.watchWorktree.mockReset().mockResolvedValue(undefined);
    ipc.unwatchWorktree.mockReset().mockResolvedValue(undefined);
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    act(() => root.render(createElement(Probe)));
    await act(async () => {});
  });

  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  const pane = () => deck.workspaces[0].panes[0];

  it("watches each effective pane cwd once, including workspace-cwd panes", async () => {
    act(() => deck.hydrate(restored()));
    await settle();

    expect(ipc.watchWorktree).toHaveBeenCalledTimes(2);
    expect(ipc.watchWorktree).toHaveBeenCalledWith("/wt/one");
    expect(ipc.watchWorktree).toHaveBeenCalledWith("/repo");

    // Unrelated deck churn must not re-register the same paths.
    act(() => deck.renamePane("ws-1", "pane-1", "renamed"));
    await settle();
    expect(ipc.watchWorktree).toHaveBeenCalledTimes(2);
  });

  it("records runtime git positions without mutating pane domain branch", async () => {
    act(() => deck.hydrate(restored()));
    await settle();

    act(() => emit({ path: "/wt/one", branch: "feature/x", head: null }));
    expect(heads.get("/wt/one")).toEqual({ branch: "feature/x" });
    expect(paneBranch(deck.workspaces[0], pane())).toBe("kd/ws/1");

    const sha = "a".repeat(40);
    act(() => emit({ path: "/repo", branch: null, head: sha }));
    expect(heads.get("/repo")).toEqual({ head: sha });
  });

  it("ignores an event for a path no pane runs at (raced a close)", async () => {
    act(() => deck.hydrate(restored()));
    await settle();

    act(() => emit({ path: "/wt/gone", branch: "x", head: null }));
    expect(heads.has("/wt/gone")).toBe(false);
  });

  it("unwatches and clears runtime state when the path leaves the deck", async () => {
    act(() => deck.hydrate(restored()));
    await settle();
    act(() => emit({ path: "/wt/one", branch: "feature/x", head: null }));
    expect(heads.has("/wt/one")).toBe(true);

    act(() => transitions.closeAgent("ws-1", "pane-1"));
    await settle();
    expect(ipc.unwatchWorktree).toHaveBeenCalledWith("/wt/one");
    expect(heads.has("/wt/one")).toBe(false);
  });

  it("backs off a refused watch across title changes and recovers even on a quiet deck", async () => {
    vi.useFakeTimers();
    let available = false;
    ipc.watchWorktree.mockImplementation(async (path: string) => {
      if (path !== "/wt/one") return;
      if (!available) throw new Error("not a repository");
      emit({ path, branch: "main", head: null });
    });
    act(() => deck.hydrate(restored()));
    await settle();

    for (let i = 0; i < 60; i++) {
      await act(async () => { deck.setPaneAutoTitle("ws-1", "pane-1", `thinking ${i}`); });
    }
    expect(pane().autoTitle).toBe("thinking 59");
    expect(ipc.watchWorktree).toHaveBeenCalledTimes(2);

    // Even the shortest backoff allows only eight retries in ten minutes.
    await act(() => vi.advanceTimersByTimeAsync(600_000));
    const attempts = ipc.watchWorktree.mock.calls.length;
    expect(attempts).toBeGreaterThan(2);
    expect(attempts).toBeLessThanOrEqual(10);
    available = true;
    await act(() => vi.advanceTimersByTimeAsync(600_000));
    expect(heads.get("/wt/one")).toEqual({ branch: "main" });
    expect(ipc.watchWorktree).toHaveBeenCalledTimes(attempts + 1);
  });

  it("keeps the new HEAD when a previous watch for the same path fails late", async () => {
    vi.useFakeTimers();
    let refuse!: () => void;
    ipc.watchWorktree.mockReturnValueOnce(new Promise<void>((_, reject) => {
      refuse = () => reject(new Error("old watch"));
    }));
    act(() => deck.hydrate(restored()));
    act(() => transitions.closeAgent("ws-1", "pane-1"));
    act(() => deck.hydrate(restored()));
    act(() => emit({ path: "/wt/one", branch: "new", head: null }));
    await act(async () => { refuse(); });
    await act(() => vi.advanceTimersByTimeAsync(600_000));
    expect(heads.get("/wt/one")).toEqual({ branch: "new" });
    expect(ipc.watchWorktree).toHaveBeenCalledTimes(3);
  });

  it("cancels retries and releases a watch that finishes after unmount", async () => {
    vi.useFakeTimers();
    let finish!: () => void;
    ipc.watchWorktree.mockRejectedValueOnce(new Error("not a repository"))
      .mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; }));
    act(() => deck.hydrate(restored()));
    await settle();
    act(() => root.render(null));
    expect(ipc.unwatchWorktree).not.toHaveBeenCalledWith("/repo");
    await act(async () => { finish(); });
    await act(() => vi.advanceTimersByTimeAsync(600_000));
    expect(ipc.watchWorktree).toHaveBeenCalledTimes(2);
    expect(ipc.unwatchWorktree).toHaveBeenCalledWith("/repo");
  });

  it("keeps a remounted controller's watch when the old registration finishes late", async () => {
    let finish!: () => void;
    ipc.watchWorktree.mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; }));
    act(() => deck.hydrate(restored()));
    act(() => root.render(null));
    await act(async () => { root.render(createElement(Probe)); });
    await act(async () => { deck.hydrate(restored()); });
    await act(async () => { finish(); });
    expect(ipc.unwatchWorktree).not.toHaveBeenCalledWith("/wt/one");
  });
});
