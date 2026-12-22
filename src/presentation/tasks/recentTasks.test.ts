import { describe, expect, it } from "vitest";
import { heldAt } from "./published.test-support";
import { RECENT_TASKS, recentAfter } from "./recentTasks";

describe("the tasks opened last", () => {
  const { board } = heldAt(4, 27);

  it("puts the one opened first, once, and lets go of one the board has not", () => {
    expect(recentAfter([], "uid-notes", board)).toEqual(["uid-notes"]);
    expect(recentAfter(["uid-plan", "uid-gone", "uid-notes"], "uid-notes", board)).toEqual(["uid-notes", "uid-plan"]);
    const same = ["uid-notes", "uid-plan"];
    expect(recentAfter(same, "uid-notes", board)).toBe(same);
  });

  it("keeps no more than it may", () => {
    const uids = Object.keys(board.tasks);
    expect(uids.length).toBe(RECENT_TASKS + 1);
    const full = uids.slice(1);
    expect(recentAfter(full, uids[0] ?? "", board)).toEqual(uids.slice(0, RECENT_TASKS));
  });
});
