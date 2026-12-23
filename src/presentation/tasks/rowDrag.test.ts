import { describe, expect, it } from "vitest";
import { IDLE, dropStateOf, ghostBox, liftRow, moveRow, releaseRow, rowMovesOf, viewOnScreen, type RowMoves } from "./rowDrag";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import { taskByKey } from "./boardView";
import { LAST_LIFE, heldAt } from "./published.test-support";
import { present } from "@keepdeck/plugin-api/testing";

describe("a task on the board held on screen", () => {
  it("is the one its key names, on the team shown, and none otherwise", () => {
    // Life 2 at 13: task-1 is team-1's, task-3 team-2's.
    const { board } = heldAt(2, 13);
    expect(viewOnScreen(board, "task-3", [{ id: "team-2" }])?.head.uid).toBe("uid-site");
    expect(viewOnScreen(board, "task-3", [{ id: "team-1" }])).toBeNull();
    expect(viewOnScreen(board, "task-9", [{ id: "team-1" }])).toBeNull();
    expect(viewOnScreen(board, null, [{ id: "team-1" }])).toBeNull();
    expect(viewOnScreen(null, "task-1", [{ id: "team-1" }])).toBeNull();
  });
});

const grip = { width: 200, offsetX: 20, offsetY: 10 };
const HELD: TaskRefusal = { kind: "blocked-by-open", blockers: ["task-2"] };
const moves: RowMoves = { from: "todo", targets: new Set(["in-progress", "done"]), refused: new Map([["review", HELD]]) };

describe("rowDrag", () => {
  it("a row lifted flies from where the drag began, to its targets, and follows the pointer", () => {
    const dragging = liftRow("task-1", 16, 10, grip, moves);
    expect(dragging).toEqual({ kind: "dragging", id: "task-1", x: 16, y: 10, grip, ...moves });
    expect(moveRow(dragging, 100, 50)).toEqual({ ...dragging, x: 100, y: 50 });
    expect(ghostBox(dragging)).toEqual({ left: 16 - 20, top: 0, width: 200 });
    expect(moveRow(IDLE, 100, 50)).toBe(IDLE);
    expect(ghostBox(IDLE)).toBeNull();
  });

  it("a row whose task vanished under the press is not lifted", () => {
    expect(liftRow("task-9", 50, 50, grip, null)).toBe(IDLE);
  });

  it("goes where the board lets its task, and carries why it may not elsewhere", () => {
    const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
    const task = present(taskByKey(board, "task-4"), "task-4");
    const facts = { ...task.facts, moves: ["todo" as const], refusedMoves: [{ to: "done" as const, refusal: HELD }] };
    expect(rowMovesOf({ ...task, facts })).toEqual({ from: "blocked", targets: new Set(["todo"]), refused: new Map([["done", HELD]]) });
  });

  it("a release over a target moves; over a group that refuses it, says why; over its own, over none, or with nothing in flight, nothing", () => {
    const dragging = liftRow("task-1", 50, 50, grip, moves);
    expect(releaseRow(dragging, "done")).toEqual({ id: "task-1", to: "done", refusal: null });
    expect(releaseRow(dragging, "review")).toEqual({ id: "task-1", to: "review", refusal: HELD });
    expect(releaseRow(dragging, "todo")).toBeNull();
    expect(releaseRow(dragging, null)).toBeNull();
    expect(releaseRow(IDLE, "done")).toBeNull();
  });

  it("groups read their part in the drag", () => {
    const dragging = liftRow("task-1", 50, 50, grip, moves);
    expect(dropStateOf("done", dragging, null)).toBe("ok");
    expect(dropStateOf("done", dragging, "done")).toBe("over");
    expect(dropStateOf("review", dragging, "review")).toBe("no");
    expect(dropStateOf("done", IDLE, "done")).toBeNull();
  });

  it("the group of the task's own status is neither a target nor a refusal, wherever its row stands", () => {
    // A task in review under an epic in progress: its row stands there.
    const dragging = liftRow("task-2", 50, 50, grip, { from: "review", targets: new Set(["in-progress"]), refused: new Map() });
    expect(dropStateOf("review", dragging, "review")).toBeNull();
    expect(dropStateOf("in-progress", dragging, "in-progress")).toBe("over");
    expect(dropStateOf("done", dragging, "done")).toBe("no");
  });
});
