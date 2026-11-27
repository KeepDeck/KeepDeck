import { describe, expect, it } from "vitest";
import { heldAt } from "./published.test-support";
import { countsLine } from "./teamCardTasksLine";

describe("countsLine", () => {
  it("says the card's line from the counts the board publishes, and nothing for a team it holds no task of", () => {
    expect(countsLine(heldAt(1, 9).board.teams["team-1"]?.counts)).toBe("2 open");
    expect(countsLine(undefined)).toBeNull();
    const zero = { backlog: 0, todo: 0, "in-progress": 0, blocked: 0, review: 0, done: 0, cancelled: 0 };
    expect(countsLine({ ...zero, todo: 1, "in-progress": 2, blocked: 1, review: 3 })).toBe("3 open · 1 blocked · 3 in review");
    expect(countsLine({ ...zero, todo: 1 })).toBe("1 open");
    expect(countsLine({ ...zero, done: 4, backlog: 2 })).toBe("4 done");
    expect(countsLine({ ...zero, done: 1, cancelled: 1 })).toBe("1 done");
    expect(countsLine(zero)).toBeNull();
  });
});
