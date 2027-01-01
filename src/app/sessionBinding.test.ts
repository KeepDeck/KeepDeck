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
  it("reports accepted identities and resets only a replaced conversation", () => {
    const store = createDeckStore();
    createDeckActions(store).createWorkspace(
      seatOnRoot({
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "ws",
        folders: [{ id: "root", path: "/repo" }],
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
    const heard: string[] = [];
    binding.subscribe((bound) => heard.push(bound.sessionId));
    const says = (sessionId: string, source: string) => bridge.say({ paneId: "pane-1", agent: "claude", reporter: "4021", sessionId, source });

    // A launch resumes it; the same process then compacts it, and clears it.
    says("old", "resume");
    says("old", "compact");
    says("new", "clear");
    expect(heard).toEqual(["old", "old", "new"]);
    expect(began).toEqual(["new"]);
    // Its next process: resumed again, then one that starts afresh.
    attribution.retire("pane-1");
    says("new", "resume");
    attribution.retire("pane-1");
    says("fresh", "startup");
    expect(heard.slice(3)).toEqual(["new", "fresh"]);
    expect(began).toEqual(["new", "fresh"]);
  });
});
