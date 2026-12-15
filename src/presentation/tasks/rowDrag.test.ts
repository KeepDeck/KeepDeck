import { describe, expect, it } from "vitest";
import { IDLE, dropStateOf, ghostBox, liftRow, moveRow, releaseRow, viewOnScreen } from "./rowDrag";
import { heldAt } from "./published.test-support";

describe("a task on the board held on screen", () => {
  it("is the one its key names, on the team shown, and none otherwise", () => {
    // Life 2 at 13: task-1 is team-1's, task-3 team-2's.
    const { board } = heldAt(2, 13);
    expect(viewOnScreen(board, "task-3", "team-2")?.head.uid).toBe("uid-site");
    expect(viewOnScreen(board, "task-3", "team-1")).toBeNull();
    expect(viewOnScreen(board, "task-9", "team-1")).toBeNull();
    expect(viewOnScreen(board, null, "team-1")).toBeNull();
    expect(viewOnScreen(null, "task-1", "team-1")).toBeNull();
  });
});

const grip = { width: 200, offsetX: 20, offsetY: 10 };
const targets = new Set(["in-progress", "done"] as const);

describe("rowDrag", () => {
  it("a row lifted flies from where the drag began, to its targets, and follows the pointer", () => {
    const dragging = liftRow("task-1", 16, 10, grip, targets);
    expect(dragging).toEqual({ kind: "dragging", id: "task-1", x: 16, y: 10, grip, targets });
    expect(moveRow(dragging, 100, 50)).toEqual({ ...dragging, x: 100, y: 50 });
    expect(ghostBox(dragging)).toEqual({ left: 16 - 20, top: 0, width: 200 });
    expect(moveRow(IDLE, 100, 50)).toBe(IDLE);
    expect(ghostBox(IDLE)).toBeNull();
  });

  it("a row whose task vanished under the press is not lifted", () => {
    expect(liftRow("task-9", 50, 50, grip, null)).toBe(IDLE);
  });

  it("a release over a target moves; over anything else, or with nothing in flight, nothing", () => {
    const dragging = liftRow("task-1", 50, 50, grip, targets);
    expect(releaseRow(dragging, "done")).toEqual({ id: "task-1", to: "done" });
    expect(releaseRow(dragging, "review")).toBeNull();
    expect(releaseRow(dragging, null)).toBeNull();
    expect(releaseRow(IDLE, "done")).toBeNull();
  });

  it("groups read their part in the drag", () => {
    const dragging = liftRow("task-1", 50, 50, grip, targets);
    expect(dropStateOf("done", dragging, null)).toBe("ok");
    expect(dropStateOf("done", dragging, "done")).toBe("over");
    expect(dropStateOf("review", dragging, "review")).toBe("no");
    expect(dropStateOf("done", IDLE, "done")).toBeNull();
  });
});
