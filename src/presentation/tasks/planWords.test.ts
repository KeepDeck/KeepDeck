import { describe, expect, it } from "vitest";
import type { CopyPlan } from "../../ipc/generated/tasks/CopyPlan";
import { copyWords } from "./planWords";

describe("what a copy's confirm says", () => {
  const plan = (over: Partial<CopyPlan> = {}): CopyPlan => ({ lands: "todo", epic: null, leavesEpic: null, ...over });
  const source = { openBlockers: [], tasks: 0 } as const;

  it("of a task: where it lands, what it is tied to, and what stays behind", () => {
    expect(copyWords(plan({ epic: "task-1" }), { ...source, openBlockers: ["task-2"] }).split("\n")).toEqual([
      "A new task with its brief, priority, labels and artifacts under the same title, in To do, unassigned.",
      "Under task-1; still blocked by task-2.",
      "Without its comments or history.",
    ]);
    expect(copyWords(plan({ lands: "backlog" }), source).split("\n")).toEqual([
      "A new task with its brief, priority, labels and artifacts under the same title, in Backlog, unassigned.",
      "Without its comments or history.",
    ]);
  });

  it("says a copy does not go under a task that is closed", () => {
    expect(copyWords(plan({ leavesEpic: "task-1" }), source)).toContain("\nNot under task-1, which is closed.\n");
  });

  it("of one with tasks under it: a task as any other, without them", () => {
    expect(copyWords(plan({ epic: "task-1" }), { openBlockers: ["task-9"], tasks: 8 }).split("\n").slice(1)).toEqual([
      "Under task-1; still blocked by task-9.",
      "Without its 8 subtasks, comments or history.",
    ]);
  });
});
