import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { parentsOf, type HeldBoard } from "./boardView";
import { pathLines, pathViewOf } from "./pathView";
import { LAST_LIFE, heldAt } from "./published.test-support";

const published = heldAt(LAST_LIFE.life, LAST_LIFE.version);
const epic = present(published.snapshot.tasks.find((task) => task.head.id === "task-1"), "an epic");

/** The task `n` under the task `under`. */
const task = (n: number, under: number | null, status: TaskStatus = "todo"): TaskView => ({
  head: { ...epic.head, uid: `uid-${n}`, id: `task-${n}`, title: `Title ${n}`, status },
  facts: { ...epic.facts, epic: under === null ? null : `task-${under}` },
});
const boardOf = (tasks: TaskView[]): HeldBoard => ({
  ...published.board,
  tasks: Object.fromEntries(tasks.map((one) => [one.head.uid, one])),
  queue: tasks.map((one) => one.head.id),
});
/** Task-1 the topmost, each next one under it, down to one with `parents`. */
const chain = (parents: number) => Array.from({ length: parents + 1 }, (_, n) => task(n + 1, n === 0 ? null : n));
const last = (tasks: TaskView[]) => tasks[tasks.length - 1];
const viewIn = (tasks: TaskView[], one: TaskView) => pathViewOf(one, boardOf(tasks));
const pathOf = (parents: number) => present(viewIn(chain(parents), last(chain(parents))), "a path");

describe("the parents of a task", () => {
  const up = (tasks: TaskView[], one = last(tasks)) => parentsOf(boardOf(tasks), one).map((parent) => parent.head.id);

  it("are told topmost first, at any depth", () => {
    expect([up(chain(0)), up(chain(1)), up(chain(3))]).toEqual([[], ["task-1"], ["task-1", "task-2", "task-3"]]);
  });

  it("end where the way comes round, and at one the board does not hold", () => {
    expect(up([task(1, 3), task(2, 1), task(3, 2)])).toEqual(["task-1", "task-2"]);
    expect(up([task(1, 1)])).toEqual([]);
    // Round further up, past the task itself.
    expect(up([task(1, 2), task(2, 1), task(3, 2)])).toEqual(["task-1", "task-2"]);
    expect(up([task(2, 9), task(3, 2)])).toEqual(["task-2"]);
  });
});

describe("the path over the title", () => {
  /** Its lines in short: what folds in brackets, then the parent. */
  const said = (parents: number, whole = false) =>
    pathLines(pathOf(parents), whole).map(({ fold, parent }) => [fold && `[${fold.words}]`, parent?.id].filter(Boolean).join(" "));

  it("is the topmost parent and the nearest, and what is between them is folded", () => {
    expect(viewIn(chain(0), last(chain(0)))).toBeNull();
    expect([1, 2, 3, 10].map((parents) => said(parents))).toEqual([["task-1"], ["task-1", "task-2"], ["task-1", "[1 more] task-3"], ["task-1", "[8 more] task-10"]]);
  });

  it("unfolds into every parent in one list, the topmost first; two have nothing to unfold", () => {
    expect(said(3, true)).toEqual(["task-1", "task-2", "task-3", "[Show less]"]);
    expect(said(2, true)).toEqual(said(2));
    const foldOf = (whole: boolean) => present(pathLines(pathOf(10), whole).find((line) => line.fold !== null), "what folds");
    // One line to the page, folded or not: the keyboard stays on it.
    expect(foldOf(true).key).toBe(foldOf(false).key);
    expect([foldOf(false).fold?.open, foldOf(true).fold?.open]).toEqual([false, true]);
  });

  it("counts the tasks under the nearest alone", () => {
    expect(pathOf(3).parents.map((parent) => parent.count !== null)).toEqual([false, false, true]);
  });
});

describe("the steps beside it", () => {
  const under = [task(1, null), task(2, 1), task(3, 1, "in-progress"), task(4, 1, "done"), task(5, 1), task(6, 1, "cancelled"), task(7, null)];
  const steps = (n: number, tasks = under) => {
    const view = present(viewIn(tasks, present(tasks.find((one) => one.head.id === `task-${n}`), "it")), "a path");
    return [view.previous.to, view.next.to];
  };

  it("go through the open tasks of the parent in the order of its list, and not round its ends", () => {
    expect([steps(3), steps(2), steps(5)]).toEqual([
      [null, "task-2"],
      ["task-3", "task-5"],
      ["task-2", null],
    ]);
  });

  it("go from a closed task on to the first open one, so one is closed after another", () => {
    expect([steps(4), steps(6)]).toEqual([
      [null, "task-3"],
      [null, "task-3"],
    ]);
  });

  it("name the task they lead to, and lead nowhere from the only open one", () => {
    expect(viewIn(under, under[1])?.next.tip).toBe("Next open subtask: task-5 · Title 5");
    const alone = [task(1, null), task(2, 1), task(3, 1, "done")];
    expect(steps(2, alone)).toEqual([null, null]);
    expect(viewIn(alone, alone[1])?.previous.tip).toBe("Previous open subtask");
  });
});
