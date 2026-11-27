import { describe, expect, it } from "vitest";
import { task } from "../../domain/tasks/testSupport";
import { heldAt } from "./published.test-support";
import { countsLine, teamCardTasksLine } from "./teamCardTasksLine";

describe("countsLine", () => {
  it("says the card's line from the counts the board publishes, and nothing for a team it holds no task of", () => {
    expect(countsLine(heldAt(1, 9).board.teams["team-1"]?.counts)).toBe("2 open");
    expect(countsLine(undefined)).toBeNull();
    const zero = { backlog: 0, todo: 0, "in-progress": 0, blocked: 0, review: 0, done: 0, cancelled: 0 };
    expect(countsLine({ ...zero, todo: 1, "in-progress": 2, blocked: 1, review: 3 })).toBe("3 open · 1 blocked · 3 in review");
    expect(countsLine({ ...zero, done: 4, backlog: 2 })).toBe("4 done");
    expect(countsLine(zero)).toBeNull();
  });
});

describe("teamCardTasksLine", () => {
  it("counts what is open and what waits on a person; a finished board says done; an empty one says nothing", () => {
    expect(
      teamCardTasksLine([
        task({ id: "task-1" }),
        task({ id: "task-2", status: "in-progress" }),
        task({ id: "task-3", status: "blocked" }),
        task({ id: "task-4", status: "review" }),
        task({ id: "task-5", status: "review" }),
        task({ id: "task-6", status: "done" }),
      ]),
    ).toBe("2 open · 1 blocked · 2 in review");
    expect(teamCardTasksLine([task({ id: "task-1" })])).toBe("1 open");
    expect(teamCardTasksLine([task({ id: "task-1", status: "done" }), task({ id: "task-2", status: "cancelled" })])).toBe("1 done");
    expect(teamCardTasksLine([])).toBeNull();
  });
});
