import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import { taskByKey } from "./boardView";
import { heldAt } from "./published.test-support";
import { lastMovesOf, taskAgeWords } from "./taskAgeWords";

const HOUR = 3_600_000;
const NOW = new Date(2026, 11, 7, 10, 10).getTime();
const lead = { kind: "role", address: "lead" } as const;

/** Life 3 at 11: the epic task-6 holds task-1, moved to done; task-4 never moved. */
const { board } = heldAt(3, 11);
const head = (id: string, over: Partial<TaskHead>): TaskHead => ({ ...present(taskByKey(board, id), id).head, ...over });

describe("how long a task has stood in its status", () => {
  it("is counted from its last move, not its last edit — the edit is told beside it", () => {
    const moved = { at: NOW - 72 * HOUR, by: lead, created: false };
    expect(taskAgeWords(head("task-4", { status: "in-progress", moved, updated: NOW - HOUR }), new Map(), NOW)).toEqual({
      text: "3d",
      lines: ["In progress for 3d", "moved by lead, Dec 4, 10:10", "last change 1h ago, Dec 7, 09:10"],
      said: "In progress for 3d; moved by lead, Dec 4, 10:10; last change 1h ago, Dec 7, 09:10",
    });
  });

  it("is counted from its making while it never moved", () => {
    const made = { at: NOW - 2 * HOUR, by: { kind: "person" }, created: true } as const;
    expect(taskAgeWords(head("task-4", { moved: made, updated: NOW - 2 * HOUR }), new Map(), NOW).lines.slice(0, 2)).toEqual(["To do for 2h", "created by you, Dec 7, 08:10"]);
  });

  it("says now in its first minute", () => {
    const just = taskAgeWords(head("task-4", { status: "review", moved: { at: NOW - 59_000, by: lead, created: false } }), new Map(), NOW);
    expect([just.text, just.lines[0]]).toEqual(["now", "Review for less than a minute"]);
  });
});

describe("the last move under an epic", () => {
  const under = (id: string, at: number, created = false) => {
    const task = present(taskByKey(board, "task-1"), "task-1");
    return { ...task, head: { ...task.head, id, uid: `uid-${id}`, status: "review" as const, moved: { at, by: lead, created } } };
  };
  const holding = (...tasks: ReturnType<typeof under>[]) => lastMovesOf({ tasks: Object.fromEntries(tasks.map((task) => [task.head.uid, task])) });
  const epic = head("task-6", { updated: NOW - 5 * HOUR });
  const third = (moves: ReturnType<typeof lastMovesOf>) => taskAgeWords(epic, moves, NOW).lines[2];

  it("is its task that moved last, one only created left out", () => {
    const moves = holding(under("task-10", NOW - 3 * HOUR), under("task-11", NOW - 2 * HOUR), under("task-12", NOW - HOUR, true));
    expect(third(moves)).toBe("task-11 moved to Review 2h ago");
  });

  it("gives way to the epic's own last change with none: tasks only created, or no task", () => {
    expect(third(holding(under("task-10", NOW, true)))).toBe("last change 5h ago, Dec 7, 05:10");
    expect(third(holding())).toBe("last change 5h ago, Dec 7, 05:10");
  });

  it("is told by the epic alone, as the board stands", () => {
    const moves = lastMovesOf(board);
    expect([...moves].map(([key, task]) => [key, task.id])).toEqual([["task-6", "task-1"]]);
    expect(taskAgeWords(head("task-6", {}), moves, NOW).lines[2]).toMatch(/^task-1 moved to Done /);
    expect(taskAgeWords(head("task-4", {}), moves, NOW).lines[2]).toMatch(/^last change /);
  });
});
