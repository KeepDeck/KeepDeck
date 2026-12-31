import { describe, expect, it, vi } from "vitest";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import type { Workspace } from "../domain/deck";
import { deckState, teamedWorkspace } from "../domain/deck/reducer.testSupport";
import { createDeckActions, draftActions } from "./deckActions";
import { createDeckStore } from "./deckStore";

const workspace = (id: string): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name: id,
  cwd: "/repo",
  worktreeBaseDir: null,
  panes: [],
});

describe("the sealed journal title", () => {
  /** A deck with one bound pane whose terminal title is decorated. */
  function boundDeck(titleAgents: () => { id: string; label: string; titleGlyphs?: string[] }[]) {
    const store = createDeckStore(undefined, titleAgents);
    const actions = draftActions(store);
    store.dispatch({
      type: "createWorkspace",
      workspace: {
        ...workspace("ws-1"),
        teams: [{ id: "team-1", name: "ws-1", location: { kind: "attached", cwd: "/repo" } }],
        panes: [{ id: "pane-1", agentType: "glyphs", team: { roleId: null, teamId: "team-1", role: "lead" }, autoTitle: "✶ fixing auth" }],
      },
      at: "2026-01-01T00:00:00.000Z",
    });
    actions.setPaneSession("ws-1", "pane-1", { id: "s-1", boundAt: "2026-01-01T00:00:00.000Z" });
    const sealedTitle = () =>
      store.getSnapshot().journal.records["ws-1"].find((record) => record.sessionId === "s-1")?.title;
    return { actions, sealedTitle };
  }
  const catalog = () => [{ id: "glyphs", label: "Glyphs", titleGlyphs: ["✶"] }];

  it("is what the header showed when the pane closed — cleaned by the catalog the store reads", () => {
    const { actions, sealedTitle } = boundDeck(catalog);
    actions.closeAgent("ws-1", "pane-1");
    expect(sealedTitle()).toBe("fixing auth");
  });

  it("is what the header showed when the session switched", () => {
    const { actions, sealedTitle } = boundDeck(catalog);
    actions.setPaneSession("ws-1", "pane-1", { id: "s-2", boundAt: "2026-01-01T00:00:01.000Z" });
    expect(sealedTitle()).toBe("fixing auth");
  });

  it("keeps the decoration for an agent the catalog does not decorate", () => {
    const { actions, sealedTitle } = boundDeck(() => []);
    actions.closeAgent("ws-1", "pane-1");
    expect(sealedTitle()).toBe("✶ fixing auth");
  });
});

describe("DeckStore", () => {
  it("applies actions synchronously and publishes the resulting snapshot", () => {
    const store = createDeckStore();
    const listener = vi.fn();
    store.subscribe(listener);

    const next = store.dispatch({ type: "createWorkspace", workspace: workspace("ws-1"), at: "2026-01-01T00:00:00.000Z" });

    expect(store.getSnapshot()).toBe(next);
    expect(next.workspaces.map((ws) => ws.id)).toEqual(["ws-1"]);
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it("does not publish reducer no-ops", () => {
    const store = createDeckStore();
    const first = workspace("ws-1");
    store.dispatch({ type: "createWorkspace", workspace: first, at: "2026-01-01T00:00:00.000Z" });
    const listener = vi.fn();
    store.subscribe(listener);

    const before = store.getSnapshot();
    const next = store.dispatch({ type: "createWorkspace", workspace: workspace("ws-1"), at: "2026-01-01T00:00:00.000Z" });

    expect(next).toBe(before);
    expect(listener).not.toHaveBeenCalled();
  });

  it("counts a revision for every change and none for a no-op", () => {
    const store = createDeckStore();
    expect(store.revision()).toBe(0);
    store.dispatch({ type: "createWorkspace", workspace: workspace("ws-1"), at: "2026-01-01T00:00:00.000Z" });
    expect(store.revision()).toBe(1);
    store.dispatch({ type: "createWorkspace", workspace: workspace("ws-1"), at: "2026-01-01T00:00:00.000Z" });
    expect(store.revision()).toBe(1);
  });

  it("applies a run of actions as one change: one revision, its listeners told once, of the last deck only", () => {
    const store = createDeckStore();
    const heard: string[][] = [];
    store.subscribe(() => heard.push(store.getSnapshot().workspaces.map((ws) => ws.id)));

    const next = store.dispatchAll([
      { type: "createWorkspace", workspace: workspace("ws-1"), at: "2026-01-01T00:00:00.000Z" },
      { type: "createWorkspace", workspace: workspace("ws-2"), at: "2026-01-01T00:00:00.000Z" },
    ]);

    expect(store.getSnapshot()).toBe(next);
    expect(next.workspaces.map((ws) => ws.id)).toEqual(["ws-1", "ws-2"]);
    expect(store.revision()).toBe(1);
    expect(heard).toEqual([["ws-1", "ws-2"]]);
  });

  it("publishes nothing, and counts no revision, for a run that changes nothing", () => {
    const store = createDeckStore();
    store.dispatch({ type: "createWorkspace", workspace: workspace("ws-1"), at: "2026-01-01T00:00:00.000Z" });
    const listener = vi.fn();
    store.subscribe(listener);
    const before = store.getSnapshot();

    expect(store.dispatchAll([{ type: "createWorkspace", workspace: workspace("ws-1"), at: "2026-01-01T00:00:00.000Z" }])).toBe(before);
    expect(store.dispatchAll([])).toBe(before);

    expect(store.revision()).toBe(1);
    expect(listener).not.toHaveBeenCalled();
  });

  it("stops publishing after unsubscribe", () => {
    const store = createDeckStore();
    const listener = vi.fn();
    const unsubscribe = store.subscribe(listener);
    unsubscribe();

    store.dispatch({ type: "createWorkspace", workspace: workspace("ws-1"), at: "2026-01-01T00:00:00.000Z" });

    expect(listener).not.toHaveBeenCalled();
  });
});

describe("createDeckActions", () => {
  it("can clear a title after the pane was replaced under the same id", () => {
    const ws = teamedWorkspace("ws", ["first", "second"]);
    const store = createDeckStore(deckState({ workspaces: [ws] }));
    const deck = createDeckActions(store);
    deck.setPaneAutoTitle("ws", "first", "");
    deck.setPaneAutoTitle("ws", "second", "");
    const working = deck.setPaneAutoTitle("ws", "second", "working");
    deck.setPaneAutoTitle("ws", "first", "");
    const cleared = deck.setPaneAutoTitle("ws", "second", "");
    expect(working.workspaces[0].panes[1].autoTitle).toBe("working");
    expect(cleared.workspaces[0].panes[1].autoTitle).toBeUndefined();
  });

  it("hands the same set back for one store", () => {
    // Two long-lived callers ask for it — the orchestrator and the hook — and
    // the doc has always promised one set per store. An action that grows
    // per-instance state would otherwise silently become two behaviours.
    const store = createDeckStore();
    expect(createDeckActions(store)).toBe(createDeckActions(store));
  });

  it("keeps two stores apart — each set dispatches to its OWN", () => {
    // Not just "different objects": any non-memoized factory satisfies that.
    // What matters is that the cache cannot hand one store's actions to the
    // other, which is the whole risk of keying by identity.
    const first = createDeckStore();
    const second = createDeckStore();
    createDeckActions(first).createWorkspace(workspace("ws-1"));

    expect(first.getSnapshot().workspaces.map((w) => w.id)).toEqual(["ws-1"]);
    expect(second.getSnapshot().workspaces).toEqual([]);
  });
});

describe("updateWorkspace", () => {
  const seeded = () => {
    const store = createDeckStore();
    const actions = createDeckActions(store);
    const ws: Workspace = {
      id: "ws-1",
      instance: createWorkspaceInstance(),
      name: "web",
      cwd: "/repo",
      worktreeBaseDir: null,
      panes: [],
    };
    actions.createWorkspace(ws);
    return { store, actions, ws };
  };

  it("answers with the array the store actually holds", () => {
    const { store, actions, ws } = seeded();
    const result = actions.updateWorkspace(ws, { name: "api" });
    expect(result.ok && result.workspaces).toBe(store.getSnapshot().workspaces);
    expect(store.getSnapshot().workspaces[0].name).toBe("api");
  });

  it("hands a refusal back and publishes nothing", () => {
    const store = createDeckStore();
    const actions = createDeckActions(store);
    const ws: Workspace = {
      ...workspace("ws-1"),
      teams: [{ id: "team-1", name: "web", location: { kind: "attached", cwd: "/repo" } }],
    };
    actions.createWorkspace(ws);
    draftActions(store).addAgentPane(ws.id, { id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } });
    const listener = vi.fn();
    store.subscribe(listener);
    const before = store.getSnapshot();

    const result = actions.updateWorkspace(ws, { cwd: "/elsewhere" });

    expect(result).toEqual({ ok: false, refusal: { kind: "cwd-not-empty", teams: 1, panes: 1 } });
    expect(store.getSnapshot()).toBe(before);
    expect(listener).not.toHaveBeenCalled();
  });
});
