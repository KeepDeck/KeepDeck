import { describe, expect, it } from "vitest";
import { fresh } from "../../ipc/generated/tasks/feedExamples";
import type { Snapshot } from "../../ipc/generated/tasks/Snapshot";
import { heldBoard, taskByKey, type BoardView, type HeldBoard } from "./boardView";

/** The board a page subscribing at `(life, version)` is shown, held. */
function shown(life: number, version: number): { snapshot: Snapshot; board: HeldBoard } {
  const message = fresh.find((one) => one.life === life && one.version === version)?.board;
  if (message?.kind !== "board" || message.stage.kind !== "ready") throw new Error(`no ready board at ${life}@${version}`);
  const snapshot = message.stage.board;
  const board: HeldBoard = {
    rev: snapshot.rev,
    tasks: Object.fromEntries(snapshot.tasks.map((task) => [task.head.uid, task])),
    teams: snapshot.teams,
    facts: snapshot.board,
    saving: snapshot.saving,
  };
  return { snapshot, board };
}

describe("a board as the page holds it", () => {
  it("is held in the stages that hold one, and in no other", () => {
    const { board } = shown(1, 9);
    const at = (stage: BoardView["stage"]): BoardView => ({ ws: "ws-1", life: 1, version: 9, stage });
    expect(heldBoard(at({ kind: "ready", board }))).toBe(board);
    expect(heldBoard(at({ kind: "retiring", board }))).toBe(board);
    expect(heldBoard(at({ kind: "loading" }))).toBeNull();
    expect(heldBoard(at({ kind: "forgetting" }))).toBeNull();
    expect(heldBoard(at({ kind: "unreadable", fault: { kind: "move-failed" } }))).toBeNull();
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
});
