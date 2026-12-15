import { describe, expect, it } from "vitest";
import { deckState, teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import { createDeckStore } from "../deckStore";
import { createRunViewStore } from "./view";

describe("the run view's notes", () => {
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
