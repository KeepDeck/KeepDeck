import { describe, expect, it } from "vitest";
import { board, task } from "../../domain/tasks/testSupport";
import { LADDER_WORDS, tasksLadder, tasksLadderOf } from "./ladderView";
import type { BoardView } from "./boardView";
import { loadFaultWords, unreadWords } from "./boardWords";
import { heldAt } from "./published.test-support";

describe("the ladder over what the board publishes", () => {
  const top = { workspaceId: "ws-1", hasTeam: true, ownerUp: true, enableRefusal: null, taskCount: 2 };
  const at = (stage: BoardView["stage"]): BoardView => ({ ws: "ws-1", life: 1, version: 1, stage });
  const { board } = heldAt(1, 9);

  it("climbs the same rungs above the board as before", () => {
    expect(tasksLadderOf({ ...top, workspaceId: null, view: null, refused: null })).toEqual({ kind: "noWorkspace" });
    expect(tasksLadderOf({ ...top, ownerUp: false, enableRefusal: "owned elsewhere", view: null, refused: null })).toEqual({ kind: "refusal", message: "owned elsewhere" });
    expect(tasksLadderOf({ ...top, hasTeam: false, view: null, refused: null })).toEqual({ kind: "noTeam" });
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

describe("ladder", () => {
  const ready = {
    kind: "ready" as const,
    board: board([task({ id: "task-1", status: "blocked" }), task({ id: "task-2", status: "review" }), task({ id: "task-3" })]),
    unsaved: null,
  };
  const base = { workspaceId: "ws-1", hasTeam: true, ownerUp: true, enableRefusal: null, state: ready, taskCount: 3 };

  it("classifies in order: no workspace, owner down (refusal or loading), no team, loading, unreadable, empty, board", () => {
    expect(tasksLadder({ ...base, workspaceId: null })).toEqual({ kind: "noWorkspace" });
    expect(tasksLadder({ ...base, ownerUp: false })).toEqual({ kind: "loading" });
    expect(tasksLadder({ ...base, ownerUp: false, enableRefusal: "task board is owned by another KeepDeck process" })).toEqual({
      kind: "refusal",
      message: "task board is owned by another KeepDeck process",
    });
    expect(tasksLadder({ ...base, hasTeam: false })).toEqual({ kind: "noTeam" });
    expect(tasksLadder({ ...base, state: { kind: "loading" } })).toEqual({ kind: "loading" });
    expect(tasksLadder({ ...base, state: { kind: "unreadable", error: "board.json is not JSON" } })).toEqual({ kind: "refusal", message: "board.json is not JSON" });
    expect(tasksLadder({ ...base, taskCount: 0 })).toEqual({ kind: "empty" });
    expect(tasksLadder(base)).toEqual({ kind: "board" });
    expect(LADDER_WORDS.empty.hint).toContain("agents read the board themselves");
  });
});
