import { describe, expect, it } from "vitest";
import { deckState, teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import { createDeckStore } from "../deckStore";
import { createRunViewStore } from "./view";

describe("the run view's notes", () => {
  it("replaces the running team filter on each publication, including disconnect", () => {
    const store = createDeckStore(deckState({ workspaces: [teamedWorkspace("ws-1", ["pane-1"])], activeId: "ws-1" }));
    let ready = true;
    const view = createRunViewStore(store, () => ready ? {
      starts: { page: 1, seq: 1, teams: {}, runningTeams: { "team-1": ["pane-1"] }, panes: {} }, lockedRoots: [], gates: {},
    } : null);
    view.publish();
    expect(view.get().runningTeams["team-1"]).toEqual(["pane-1"]);
    ready = false;
    view.publish();
    expect(view.get().runningTeams).toEqual({});
  });

  it("only explains a failed start with a reason from that attempt", () => {
    const store = createDeckStore(deckState({ workspaces: [teamedWorkspace("ws-1", ["pane-1"])], activeId: "ws-1" }));
    let run = 4;
    const view = createRunViewStore(store, () => ({
      lockedRoots: [], gates: {},
      starts: {
        page: 1,
        seq: 1,
        teams: {}, runningTeams: {},
        panes: {
          "pane-1": {
            run, status: { kind: "failed-to-start" }, cause: "planFailed",
            actions: { canWake: false, suspendBlock: "stopped", canStop: false, restart: null }, missingDir: null, failedBuild: { op: 9, index: 0 },
            wakeFailed: null, occupied: null, permit: null,
          },
        },
      },
    }));
    view.publish();
    view.notePlanFailure("pane-1", run, "Enable the shared service.");
    view.machineChanged();
    expect(view.get().planFailed["pane-1"].why).toBe("Enable the shared service.");
    run++;
    view.publish();
    expect(view.get().planFailed["pane-1"].why).toBeUndefined();
  });

  it("forgets what the person's earlier asks were told when they ask anew — never the start still under way", () => {
    const store = createDeckStore(deckState({ workspaces: [teamedWorkspace("ws-1", ["pane-1"])], activeId: "ws-1" }));
    const view = createRunViewStore(store, () => null);
    view.notePlanFailure("pane-1", 4, "the transcript store moved");
    view.markStartup("pane-1", { since: 1, slow: true });
    expect(view.clearNotes("pane-1")).toBe(true);
    expect(view.startupNote("pane-1")).toEqual({ since: 1, slow: true });
    // Nothing of an ask left: nothing to forget.
    expect(view.clearNotes("pane-1")).toBe(false);
    expect(view.clearStartup("pane-1")).toBe(true);
  });
});
