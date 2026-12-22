import { describe, expect, it } from "vitest";
import { LADDER_WORDS, tasksLadderOf } from "./ladderView";
import type { BoardView } from "./boardView";
import { loadFaultWords, notOnWords, unreadWords } from "./boardWords";
import { heldAt } from "./published.test-support";

describe("the ladder over what the board publishes", () => {
  const top = { workspaceId: "ws-1", hasTeam: true, wanted: true, ownerUp: true, enableRefusal: null, taskCount: 2 };
  const at = (stage: BoardView["stage"]): BoardView => ({ ws: "ws-1", life: 1, version: 1, stage });
  const { board } = heldAt(1, 9);

  it("climbs the rungs above the board first: no workspace, the feature off, not turned on (why), on its way, no team", () => {
    const shown = at({ kind: "ready", board });
    expect(tasksLadderOf({ ...top, workspaceId: null, view: shown, refused: null })).toEqual({ kind: "noWorkspace" });
    expect(tasksLadderOf({ ...top, ownerUp: false, enableRefusal: "owned elsewhere", view: shown, refused: null })).toEqual({ kind: "refusal", message: notOnWords("owned elsewhere") });
    expect(tasksLadderOf({ ...top, ownerUp: false, view: shown, refused: null })).toEqual({ kind: "turningOn" });
    // Off outranks what an earlier turn-on was refused with.
    expect(tasksLadderOf({ ...top, wanted: false, ownerUp: false, enableRefusal: "owned elsewhere", view: null, refused: null })).toEqual({ kind: "off" });
    // Off waits for the boards still on: they are shown until they go.
    expect(tasksLadderOf({ ...top, wanted: false, view: shown, refused: null })).toEqual({ kind: "board" });
    expect(tasksLadderOf({ ...top, hasTeam: false, view: shown, refused: null })).toEqual({ kind: "noTeam" });
    expect(LADDER_WORDS.empty.hint).toContain("ask the lead to hand it over");
  });

  it("loads until a view comes, and says why when the board was not opened", () => {
    expect(tasksLadderOf({ ...top, view: null, refused: null })).toEqual({ kind: "loading" });
    expect(tasksLadderOf({ ...top, view: null, refused: { kind: "unpublished" } })).toEqual({ kind: "refusal", message: unreadWords({ kind: "unpublished" }) });
    expect(tasksLadderOf({ ...top, view: at({ kind: "loading" }), refused: null })).toEqual({ kind: "loading" });
  });

  it("says why a board cannot be read and shows none", () => {
    const fault = { kind: "inconsistent" as const, detail: "task-3 twice" };
    const failed = tasksLadderOf({ ...top, view: at({ kind: "unreadable", fault }), refused: null });
    expect(failed).toEqual({ kind: "refusal", message: loadFaultWords(fault) });
    expect(tasksLadderOf({ ...top, view: at({ kind: "forgetting" }), refused: null }).kind).toBe("refusal");
  });

  it("shows the board held, retiring too, or says it is empty", () => {
    expect(tasksLadderOf({ ...top, view: at({ kind: "ready", board }), refused: null })).toEqual({ kind: "board" });
    expect(tasksLadderOf({ ...top, view: at({ kind: "retiring", board }), refused: null })).toEqual({ kind: "board" });
    expect(tasksLadderOf({ ...top, taskCount: 0, view: at({ kind: "ready", board }), refused: null })).toEqual({ kind: "empty" });
  });
});
