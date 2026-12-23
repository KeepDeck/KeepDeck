import { describe, expect, it } from "vitest";
import type { AgreedLinks } from "../../ipc/generated/tasks/AgreedLinks";
import { droppedLinksViewOf } from "./droppedLinksView";
import { boardOf, task } from "./madeBoard.test-support";
import { statusRing } from "./taskRowView";

const own = (...others: number[]) => others.map((n) => ({ member: null, other: `task-${n}` }));

describe("the links a transfer drops, as its confirm lists them", () => {
  /** As it opens: none is new. */
  const viewOf = (links: AgreedLinks) => droppedLinksViewOf(links, links, board);
  const board = boardOf(task(2, "in-progress"), task(3), ...Array.from({ length: 9 }, (_, at) => task(10 + at)));

  it("are what it waits on, then what waits on it, one of a task under it saying which", () => {
    const view = viewOf({ blockers: own(2), dependants: [...own(3), { member: "task-7", other: "task-3" }] });
    expect(view.groups.map(({ heading, count, rows, rest }) => [heading, count, rows.map(({ id, title, through }) => [id, title, through]), rest])).toEqual([
      ["Waits on", "1", [["task-2", "Title 2", null]], null],
      ["Unblocks", "2", [["task-3", "Title 3", null], ["task-3", "Title 3", "through its subtask task-7"]], null],
    ]);
    expect(view.groups[0].rows[0].ring).toEqual(statusRing("in-progress"));
    expect(new Set(view.groups[1].rows.map((row) => row.key)).size).toBe(2);
  });

  it("say what their going means, for one and for many, whichever way they lead", () => {
    const words = (blockers: number[], dependants: number[]) => viewOf({ blockers: own(...blockers), dependants: own(...dependants) }).words;
    expect(words([2], [])).toBe("This link is removed: it no longer waits on the task left behind.");
    expect(words([], [2])).toBe("This link is removed: the task left behind no longer waits on it.");
    expect(words([2, 3], [])).toBe("These 2 links are removed: it no longer waits on the tasks left behind.");
    expect(words([], [2, 3])).toBe("These 2 links are removed: the tasks left behind no longer wait on it.");
    expect(words([2], [3])).toBe("These 2 links are removed: it and the tasks left behind no longer wait on each other.");
  });

  it("of a long list the first few stand by name, the rest behind their count — none left out, one the board does not hold neither", () => {
    const [group] = viewOf({ blockers: own(10, 11, 12, 13, 14, 99), dependants: [] }).groups;
    expect([group.rows.map((row) => row.id), group.rest?.rows.map((row) => row.id), group.rest?.more, group.count]).toEqual([["task-10", "task-11", "task-12", "task-13"], ["task-14", "task-99"], "2 more", "6"]);
    // A fold that hides one would take the room it saves.
    expect(viewOf({ blockers: own(10, 11, 12, 13, 14), dependants: [] }).groups[0].rest).toBeNull();
  });

  it("of a long list one that came since it opened stands first, outside the fold and marked, and the words count it", () => {
    const opened = { blockers: own(10, 11, 12, 13, 14, 15), dependants: own(2) };
    const { words, groups } = droppedLinksViewOf({ ...opened, blockers: own(10, 11, 12, 13, 14, 15, 16) }, opened, board);
    expect(groups[0].rows.map((row) => [row.id, row.mark])).toEqual([["task-16", "New"], ["task-10", null], ["task-11", null], ["task-12", null]]);
    expect([groups[0].rest?.rows.map((row) => row.id), groups[0].rest?.more, groups[1].rows[0].mark]).toEqual([["task-13", "task-14", "task-15"], "3 more", null]);
    expect(words).toBe("These 8 links are removed: it and the tasks left behind no longer wait on each other. 1 of them is new since you opened this.");
  });

  it("all that came stand outside the fold, however many; one gone since is not listed", () => {
    const { words, groups } = droppedLinksViewOf({ blockers: own(2, 10, 11, 12, 13, 14, 15, 16), dependants: [] }, { blockers: own(2, 3, 16), dependants: [] }, board);
    expect([groups[0].rows.map((row) => row.id), groups[0].rest?.rows.map((row) => row.id)]).toEqual([["task-10", "task-11", "task-12", "task-13", "task-14", "task-15"], ["task-2", "task-16"]]);
    expect(words).toContain(" 6 of them are new since you opened this.");
  });

  it("is new through another subtask, or the other way round, though the task at its end was linked before", () => {
    const opened = { blockers: own(3), dependants: [{ member: "task-7", other: "task-3" }] };
    const { groups } = droppedLinksViewOf({ blockers: [...own(3), { member: "task-7", other: "task-3" }], dependants: [...opened.dependants, { member: "task-8", other: "task-3" }] }, opened, board);
    expect(groups.map(({ rows }) => rows.map((row) => [row.through, row.mark]))).toEqual([
      [["through its subtask task-7", "New"], [null, null]],
      [["through its subtask task-8", "New"], ["through its subtask task-7", null]],
    ]);
  });

  it("says plainly that all of them are new, or the only one", () => {
    const words = (...blockers: number[]) => droppedLinksViewOf({ blockers: own(...blockers), dependants: [] }, { blockers: [], dependants: [] }, board).words;
    expect(words(2)).toMatch(/ It is new since you opened this\.$/);
    expect(words(2, 3)).toMatch(/ All of them are new since you opened this\.$/);
  });
});
