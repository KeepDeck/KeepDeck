import { describe, expect, it } from "vitest";
import { droppedLinksViewOf } from "./droppedLinksView";
import { boardOf, task } from "./madeBoard.test-support";
import { statusRing } from "./taskRowView";

const own = (...others: number[]) => others.map((n) => ({ member: null, other: `task-${n}` }));

describe("the links a transfer drops, as its confirm lists them", () => {
  const board = boardOf(task(2, "in-progress"), task(3), ...Array.from({ length: 9 }, (_, at) => task(10 + at)));

  it("are what it waits on, then what waits on it, one of a task under it saying which", () => {
    const view = droppedLinksViewOf({ blockers: own(2), dependants: [...own(3), { member: "task-7", other: "task-3" }] }, board);
    expect(view.groups.map(({ heading, count, rows, rest }) => [heading, count, rows.map(({ id, title, through }) => [id, title, through]), rest])).toEqual([
      ["Waits on", "1", [["task-2", "Title 2", null]], null],
      ["Unblocks", "2", [["task-3", "Title 3", null], ["task-3", "Title 3", "through its subtask task-7"]], null],
    ]);
    expect(view.groups[0].rows[0].ring).toEqual(statusRing("in-progress"));
    expect(new Set(view.groups[1].rows.map((row) => row.key)).size).toBe(2);
  });

  it("say what their going means, for one and for many, whichever way they lead", () => {
    const words = (blockers: number[], dependants: number[]) => droppedLinksViewOf({ blockers: own(...blockers), dependants: own(...dependants) }, board).words;
    expect(words([2], [])).toBe("This link is removed: it no longer waits on the task left behind.");
    expect(words([], [2])).toBe("This link is removed: the task left behind no longer waits on it.");
    expect(words([2, 3], [])).toBe("These 2 links are removed: it no longer waits on the tasks left behind.");
    expect(words([], [2, 3])).toBe("These 2 links are removed: the tasks left behind no longer wait on it.");
    expect(words([2], [3])).toBe("These 2 links are removed: it and the tasks left behind no longer wait on each other.");
  });

  it("of a long list the first few stand by name, the rest behind their count — none left out, one the board does not hold neither", () => {
    const [group] = droppedLinksViewOf({ blockers: own(10, 11, 12, 13, 14, 99), dependants: [] }, board).groups;
    expect([group.rows.map((row) => row.id), group.rest?.rows.map((row) => row.id), group.rest?.more, group.count]).toEqual([["task-10", "task-11", "task-12", "task-13"], ["task-14", "task-99"], "2 more", "6"]);
    // A fold that hides one would take the room it saves.
    expect(droppedLinksViewOf({ blockers: own(10, 11, 12, 13, 14), dependants: [] }, board).groups[0].rest).toBeNull();
  });
});
