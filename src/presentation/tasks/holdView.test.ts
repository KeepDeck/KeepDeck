import { describe, expect, it } from "vitest";
import { holdOf, holdSentences, isHeld } from "./holdView";
import { boardOf, task } from "./madeBoard.test-support";

describe("what holds a task", () => {
  const holdOn = (...one: Parameters<typeof task>) => holdOf(boardOf(), task(...one));

  it("is what it waits on and the parent it waits with; nothing for a closed one, whatever became of its blockers", () => {
    const parent = { id: "task-9", blockers: ["task-3"] };
    expect(holdOn(1, "todo", { openBlockers: ["task-2"], waitingParent: parent })).toEqual({ waits: ["task-2"], parent });
    expect(holdOn(1, "cancelled", { openBlockers: ["task-2"] })).toEqual({ waits: [], parent: null });
    expect([{ waits: ["task-2"], parent: null }, { waits: [], parent }, { waits: [], parent: null }].map(isHeld)).toEqual([true, true, false]);
  });

  it("is said a sentence each: its own blockers, then the parent with why that one waits", () => {
    expect(holdSentences({ waits: ["task-2", "task-4"], parent: { id: "task-9", blockers: ["task-3", "task-5"] } })).toEqual(["Waits on task-2, task-4", "Waits with task-9, which waits on task-3, task-5"]);
    expect(holdSentences({ waits: [], parent: { id: "task-9", blockers: [] } })).toEqual(["Waits with task-9, which is Blocked"]);
  });
});
