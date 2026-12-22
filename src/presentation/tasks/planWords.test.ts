import { describe, expect, it } from "vitest";
import type { CopyPlan } from "../../ipc/generated/tasks/CopyPlan";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TransferMover } from "../../ipc/generated/tasks/TransferMover";
import { copyWords, transferWords } from "./planWords";

const STOPS: readonly TaskStatus[] = ["in-progress", "blocked", "review"];

/** A task as the board plans to move it: what is under way goes back to the
 * queue, everything else stays as it is. */
const mover = (id: string, was: TaskStatus, holder: string | null = null): TransferMover => {
  const stops = STOPS.includes(was);
  return { id, was, holder, stops, lands: stops ? "todo" : was };
};
const EPIC = { id: "task-1", kind: "epic" } as const;
const epic = (...movers: TransferMover[]) => transferWords({ movers, leavesEpic: null }, EPIC, "limits", "you").split("\n");
const task = (moved: TransferMover, leavesEpic: string | null = null) =>
  transferWords({ movers: [moved], leavesEpic }, { id: moved.id, kind: "task" }, "limits", "you").split("\n");

describe("what a transfer's confirm says", () => {
  it("of an epic: whose work stops, with the tasks, and where all of it lands", () => {
    expect(
      epic(
        mover("task-1", "in-progress", "lead"),
        mover("task-2", "in-progress", "impl-1"),
        mover("task-3", "review", "impl-1"),
        mover("task-4", "todo", "impl-1"),
        mover("task-5", "done", "impl-1"),
        mover("task-6", "done", "impl-1"),
      ),
    ).toEqual([
      "Move the epic task-1 and its 5 tasks to limits?",
      "Work under way stops:",
      "lead — task-1",
      "impl-1 — task-2, task-3",
      "The epic and its 3 open tasks go back to To do; the 2 done stay Done. All go unassigned. Briefs, comments and history go with them.",
    ]);
  });

  it("names three tasks of a holder and four holders, and counts the rest", () => {
    const held = (holder: string, from: number, count: number) => Array.from({ length: count }, (_, at) => mover(`task-${from + at}`, "in-progress", holder));
    const lines = epic(mover("task-1", "todo"), ...held("a", 10, 5), ...held("b", 20, 3), ...held("c", 30, 1), ...held("d", 40, 1), ...held("e", 50, 1), ...held("f", 60, 2));
    expect(lines.slice(2, 7)).toEqual([
      "a — task-10, task-11, task-12 +2",
      "b — task-20, task-21, task-22",
      "c — task-30",
      "d — task-40",
      "and 2 more — 3 tasks",
    ]);
  });

  it("says nothing of work that stops when none does, and what stays parked or closed", () => {
    expect(epic(mover("task-1", "todo"), mover("task-2", "backlog"), mover("task-3", "done"), mover("task-4", "cancelled"))).toEqual([
      "Move the epic task-1 and its 3 tasks to limits?",
      "The epic stays in To do; 1 stays in Backlog; the 2 closed stay closed. All go unassigned. Briefs, comments and history go with them.",
    ]);
    expect(epic(mover("task-1", "backlog"), mover("task-2", "backlog"), mover("task-3", "todo"))[1]).toContain(
      "The epic and its 1 parked task stay in Backlog; 1 open task stays in To do.",
    );
  });

  it("of an epic with no tasks: the epic alone", () => {
    expect(epic(mover("task-1", "todo"))).toEqual([
      "Move the epic task-1 to limits?",
      "The epic stays in To do, unassigned. Its brief, comments and history go with it.",
    ]);
  });

  it("of one task: the epic it leaves and the work that stops, each only when it is so", () => {
    expect(task(mover("task-3", "review", "impl-1"), "task-1")).toEqual([
      "Move task-3 to limits?",
      "It leaves the epic task-1 — an epic and its tasks stay on one team.",
      "It is in review with impl-1 — that stops. It goes back to To do, unassigned. Its brief, comments and history go with it.",
    ]);
    expect(task(mover("task-3", "blocked"))[1]).toMatch(/^It is blocked — that stops\. It goes back to To do/);
    expect(task(mover("task-3", "backlog"))).toEqual(["Move task-3 to limits?", "It stays in Backlog, unassigned. Its brief, comments and history go with it."]);
  });
});

describe("what a copy's confirm says", () => {
  const plan = (over: Partial<CopyPlan> = {}): CopyPlan => ({ lands: "todo", epic: null, leavesEpic: null, ...over });
  const source = { kind: "task", openBlockers: [], tasks: 0 } as const;

  it("of a task: where it lands, what it is tied to, and what stays behind", () => {
    expect(copyWords(plan({ epic: "task-1" }), { ...source, openBlockers: ["task-2"] }).split("\n")).toEqual([
      "A new task with its brief, priority, labels and artifacts under the same title, in To do, unassigned.",
      "Under the epic task-1; still blocked by task-2.",
      "Without its comments or history.",
    ]);
    expect(copyWords(plan({ lands: "backlog" }), source).split("\n")).toEqual([
      "A new task with its brief, priority, labels and artifacts under the same title, in Backlog, unassigned.",
      "Without its comments or history.",
    ]);
  });

  it("says a copy does not go under an epic that is closed", () => {
    expect(copyWords(plan({ leavesEpic: "task-1" }), source)).toContain("\nNot under the epic task-1, which is closed.\n");
  });

  it("of an epic: an empty one, without its tasks", () => {
    expect(copyWords(plan(), { ...source, kind: "epic", tasks: 8 })).toBe(
      "An empty epic: its brief, priority, labels and artifacts under the same title, in To do, unassigned — without its 8 tasks, comments or history.",
    );
    expect(copyWords(plan(), { ...source, kind: "epic" })).toContain("without its comments or history");
    // It waits on what its source does.
    expect(copyWords(plan(), { ...source, kind: "epic", openBlockers: ["task-9"] }).split("\n")[1]).toBe("Still blocked by task-9.");
  });
});
