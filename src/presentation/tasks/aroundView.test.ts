import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { aroundOf, relativeOf } from "./aroundView";
import type { HeldBoard } from "./boardView";
import { LAST_LIFE, heldAt } from "./published.test-support";

const published = heldAt(LAST_LIFE.life, LAST_LIFE.version);
const like = present(published.snapshot.tasks.find((task) => task.head.id === "task-1"), "a task");
const task = (n: number, facts: Partial<TaskView["facts"]> = {}, status: TaskView["head"]["status"] = "todo"): TaskView => ({
  head: { ...like.head, uid: `uid-${n}`, id: `task-${n}`, status },
  facts: { ...like.facts, epic: null, epicTasks: null, openBlockers: [], unblocks: [], ...facts },
});
const boardOf = (...tasks: TaskView[]): HeldBoard => ({ ...published.board, queue: tasks.map((one) => one.head.id), tasks: Object.fromEntries(tasks.map((one) => [one.head.uid, one])) });
const around = (open: TaskView, ...others: TaskView[]) => aroundOf(boardOf(open, ...others), open).map(({ task: { head }, as }) => `${head.id} ${as}`);

describe("what stands around a task", () => {
  it("is its parent, what it waits on, its subtasks, the parents above, and what it lets go", () => {
    const open = task(10, { epic: "task-3", openBlockers: ["task-20"], unblocks: ["task-30"] });
    const found = around(open, task(1), task(2, { epic: "task-1" }), task(3, { epic: "task-2" }), task(11, { epic: "task-10" }), task(20), task(30));
    expect(found).toEqual(["task-3 parent", "task-20 waits on", "task-11 subtask", "task-2 above", "task-1 above", "task-30 unblocks"]);
  });

  it("is what its parent waits on too, right after its own blockers; one that is both stands as its own", () => {
    const open = task(10, { epic: "task-3", openBlockers: ["task-20"], waitingParent: { id: "task-1", blockers: ["task-20", "task-21"] } });
    expect(around(open, task(1), task(3, { epic: "task-1" }), task(11, { epic: "task-10" }), task(20), task(21))).toEqual(["task-3 parent", "task-20 waits on", "task-21 parent waits on", "task-11 subtask", "task-1 above"]);
  });

  it("leaves out what is closed, and a closed task waits on nothing", () => {
    const others = [task(11, { epic: "task-10" }, "done"), task(20), task(30, {}, "done")];
    const links = { openBlockers: ["task-20"], unblocks: ["task-30"] };
    expect(around(task(10, links), ...others)).toEqual(["task-20 waits on"]);
    expect(around(task(10, links, "done"), ...others)).toEqual([]);
  });

  it("names a task once, by the first it is", () => {
    expect(around(task(10, { openBlockers: ["task-11"], unblocks: ["task-11", "task-10"] }), task(11, { epic: "task-10" }))).toEqual(["task-11 waits on"]);
  });
});

describe("a near relative of a task", () => {
  it("is a subtask of it, or of its parent, open or closed; never itself, nor one that only has no parent too", () => {
    const open = task(10, { epic: "task-3" });
    expect(relativeOf(open, task(11, { epic: "task-10" }, "done"))).toEqual({ as: "subtask", near: 0 });
    expect(relativeOf(open, task(12, { epic: "task-3" }))).toEqual({ as: "same parent", near: 1 });
    expect([relativeOf(open, open), relativeOf(open, task(13, { epic: "task-4" })), relativeOf(task(1), task(2))]).toEqual([null, null, null]);
  });
});
