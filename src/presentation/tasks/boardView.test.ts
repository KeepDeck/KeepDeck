import { describe, expect, it } from "vitest";
import { heldBoard, taskByKey, viewsOfTeam, type BoardView } from "./boardView";
import { heldAt as shown } from "./published.test-support";

describe("a board as the page holds it", () => {
  it("is held in the stages that hold one, and in no other", () => {
    const { board } = shown(1, 9);
    const at = (stage: BoardView["stage"]): BoardView => ({ ws: "ws-1", life: 1, version: 9, stage });
    expect(heldBoard(at({ kind: "ready", board }))).toBe(board);
    expect(heldBoard(at({ kind: "retiring", board }))).toBe(board);
    expect(heldBoard(at({ kind: "loading" }))).toBeNull();
    expect(heldBoard(at({ kind: "forgetting" }))).toBeNull();
    expect(heldBoard(at({ kind: "unreadable", fault: { kind: "failed", cause: { code: "busy" } } }))).toBeNull();
    expect(heldBoard(null)).toBeNull();
  });

  it("finds a task by the key the facts name it by", () => {
    const { snapshot, board } = shown(1, 9);
    for (const task of snapshot.tasks) expect(taskByKey(board, task.head.id)).toBe(task);
    expect(taskByKey(board, "task-99")).toBeUndefined();
  });

  it("finds a task by the key it has on the board asked, not on one before it", () => {
    // Life 2: the copy is task-4 at 16, and task-5 at 19 once decided again.
    const before = shown(2, 16).board;
    const after = shown(2, 19).board;
    expect(taskByKey(before, "task-4")?.head.uid).toBe("uid-copy");
    expect(taskByKey(after, "task-5")?.head.uid).toBe("uid-copy");
    expect(taskByKey(after, "task-4")?.head.uid).toBe("uid-another");
  });

  it("holds each team's tasks apart", () => {
    const { snapshot, board } = shown(1, 9);
    const mixed = { ...board, tasks: { ...board.tasks, "uid-web": { ...snapshot.tasks[0], head: { ...snapshot.tasks[0].head, uid: "uid-web", teamId: "team-2" } } } };
    expect(viewsOfTeam(mixed, "team-1").map((task) => task.head.uid).sort()).toEqual(snapshot.tasks.map((task) => task.head.uid).sort());
    expect(viewsOfTeam(mixed, "team-2").map((task) => task.head.uid)).toEqual(["uid-web"]);
    expect(viewsOfTeam(mixed, "team-3")).toEqual([]);
  });
});
