import { describe, expect, it } from "vitest";
import { newTaskFormViewOf } from "./newTaskFormView";
import { heldAt } from "./published.test-support";

const ROSTER = ["lead", "impl-1", "impl-2"];

describe("the new-task form over what the board publishes", () => {
  it("offers the board's kinds, priorities and start statuses, and the epics it says new work may go under", () => {
    // Life 3 at 4: the epic task-6 is open, and team-1's new work may go under it.
    const { board } = heldAt(3, 4);
    const view = newTaskFormViewOf(ROSTER, board, "team-1", "task-6");
    expect(view.kindOptions).toEqual([{ value: "task", label: "Task" }, { value: "epic", label: "Epic" }]);
    expect(view.kindOptions.map((option) => option.value)).toEqual(board.facts.kinds);
    expect(view.priorityOptions.map((option) => option.value)).toEqual(board.facts.priorities);
    expect(view.statusOptions.map((option) => option.value)).toEqual(board.facts.createStatuses);
    expect(view.epicOptions).toEqual([{ value: "", label: "No epic" }, { value: "task-6", label: "task-6 · Ship the docs" }]);
    expect(view.draft).toMatchObject({ parent: "task-6", priority: board.facts.defaultPriority });
    expect(view.bodyPlaceholder).toBe(`What to do — markdown, up to ${Math.round(board.facts.caps.body / 1024)} KiB; a long brief belongs in an artifact`);
  });

  it("opens under no epic when the one it was asked in takes no new work, is not on the board, or the team has none", () => {
    const { board } = heldAt(3, 4);
    expect(newTaskFormViewOf(ROSTER, board, "team-1", "task-4").draft.parent).toBe("");
    expect(newTaskFormViewOf(ROSTER, board, "team-1", "task-9").draft.parent).toBe("");
    expect(newTaskFormViewOf(ROSTER, board, "team-9", null).epicOptions).toEqual([{ value: "", label: "No epic" }]);
  });

  it("offers the pool first, then the roster, says which addresses teammates use, and names the start statuses", () => {
    const { board } = heldAt(3, 4);
    const view = newTaskFormViewOf(ROSTER, board, "team-1", null);
    expect(view.assigneeOptions.map((o) => o.value)).toEqual(["", "lead", "impl-1", "impl-2"]);
    expect(view.addressHint).toContain("lead · impl-1 · impl-2");
    expect(newTaskFormViewOf([], board, "team-1", null).addressHint).toContain("unassigned");
    expect(view.statusOptions).toEqual([
      { value: "todo", label: "To do" },
      { value: "backlog", label: "Backlog" },
    ]);
  });
});
