import { describe, expect, it, vi } from "vitest";
import type { SessionBound } from "../ipc/sessions";
import { seatOnRoot } from "../domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { createDeckActions } from "./deckActions";
import { createDeckStore } from "./deckStore";
import { createPaneAttribution } from "./paneAttribution";
import { createSessionBinding } from "./sessionBinding";

/** The bridge's lane, as a test speaks on it. */
const bridge = vi.hoisted(() => ({ say: (_report: SessionBound) => {} }));
vi.mock("../ipc/sessions", () => ({
  onSessionBound: (handler: (report: SessionBound) => void) => {
    bridge.say = handler;
    return Promise.resolve(() => {});
  },
}));

describe("createSessionBinding", () => {
  it("says a session is continued once per process, and only when it is the one the pane had", () => {
    const store = createDeckStore();
    createDeckActions(store).createWorkspace(
      seatOnRoot({
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "ws",
        cwd: "/repo",
        worktreeBaseDir: null,
        panes: [{ id: "pane-1", agentType: "claude", session: { id: "old", boundAt: "2026-12-25T00:00:00Z" } }],
      }),
    );
    const attribution = createPaneAttribution({
      workspaces: () => store.getSnapshot().workspaces,
      reports: () => true,
      swapSources: () => ["resume", "clear", "compact"],
    });
    const began: string[] = [];
    const lifecycle = { retire: () => {}, beginSession: (_pane: string, session: string) => began.push(session), endSession: () => {} };
    const binding = createSessionBinding(store, lifecycle, attribution);
    const heard: (true | undefined)[] = [];
    binding.subscribe((bound) => heard.push(bound.continued));
    const says = (sessionId: string, source: string) => bridge.say({ paneId: "pane-1", agent: "claude", reporter: "4021", sessionId, source });

    // A launch resumes it; the same process then compacts it, and clears it.
    says("old", "resume");
    says("old", "compact");
    says("new", "clear");
    expect(heard).toEqual([true, undefined, undefined]);
    expect(began).toEqual(["new"]);
    // Its next process: resumed again, then one that starts afresh.
    attribution.retire("pane-1");
    says("new", "resume");
    attribution.retire("pane-1");
    says("fresh", "startup");
    expect(heard.slice(3)).toEqual([true, undefined]);
    expect(began).toEqual(["new", "fresh"]);
  });
});
