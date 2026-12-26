import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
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
    const uids = Array.from({ length: RECENT_TASKS + 1 }, (_, n) => `uid-${n}`);
    const crowded = { tasks: Object.fromEntries(uids.map((uid) => [uid, present(board.tasks["uid-plan"], "a task")])) };
    expect(recentAfter(uids.slice(1), "uid-0", crowded)).toEqual(uids.slice(0, RECENT_TASKS));
    // Eight were kept once: such a list goes on, and loses none.
    expect(recentAfter(uids.slice(1, 9), "uid-0", crowded)).toEqual(uids.slice(0, 9));
  });
});
