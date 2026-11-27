import { describe, expect, it } from "vitest";
import { board, task } from "../../domain/tasks/testSupport";
import { newTaskFormView, newTaskFormViewOf } from "./newTaskFormView";
import { heldAt } from "./published.test-support";

const ROSTER = ["lead", "impl-1", "impl-2"];

describe("the new-task form over what the board publishes", () => {
  it("offers the board's kinds, priorities and start statuses, and the epics it says new work may go under", () => {
    // Life 3 at 4: the epic task-6 is open, and team-1's new work may go under it.
    const { board } = heldAt(3, 4);
    const view = newTaskFormViewOf(ROSTER, board, "team-1", "task-6");
    expect(view.kindOptions.map((option) => option.value)).toEqual(board.facts.kinds);
    expect(view.priorityOptions.map((option) => option.value)).toEqual(board.facts.priorities);
    expect(view.statusOptions.map((option) => option.value)).toEqual(board.facts.createStatuses);
    expect(view.epicOptions).toEqual([{ value: "", label: "No epic" }, { value: "task-6", label: "task-6 · Ship the docs" }]);
    expect(view.draft).toMatchObject({ parent: "task-6", priority: board.facts.defaultPriority });
    expect(view.bodyPlaceholder).toBe(`What to do — markdown, up to ${Math.round(board.facts.caps.body / 1024)} KiB; a long brief belongs in an artifact`);
  });

  it("opens under no epic when the one it was asked in takes no new work, or the team has none", () => {
    const { board } = heldAt(3, 4);
    expect(newTaskFormViewOf(ROSTER, board, "team-1", "task-4").draft.parent).toBe("");
    expect(newTaskFormViewOf(ROSTER, board, "team-9", null).epicOptions).toEqual([{ value: "", label: "No epic" }]);
  });
});

describe("newTaskFormView — the kind and the epic", () => {
  it("offers work or an epic, and the team's open epics — none first — opening in the epic it was asked in", () => {
    const b = board([task({ id: "task-1", kind: "epic", title: "Plan" }), task({ id: "task-2", kind: "epic", status: "done" }), task({ id: "task-3", kind: "epic", teamId: "team-2" })], 4);
    const view = newTaskFormView(ROSTER, b, "team-1", "task-1");
    expect(view.kindOptions).toEqual([{ value: "task", label: "Task" }, { value: "epic", label: "Epic" }]);
    expect(view.epicOptions).toEqual([{ value: "", label: "No epic" }, { value: "task-1", label: "task-1 · Plan" }]);
    expect(view.draft.parent).toBe("task-1");
    expect(newTaskFormView(ROSTER, null, null, null).epicOptions).toEqual([{ value: "", label: "No epic" }]);
    // Without a board, or without a team, there is no epic to offer.
    expect(newTaskFormView(ROSTER, b, null, null).epicOptions).toEqual([{ value: "", label: "No epic" }]);
    expect(newTaskFormView(ROSTER, null, "team-1", null).epicOptions).toEqual([{ value: "", label: "No epic" }]);
    // Opened in an epic new work cannot go under: it starts under none.
    expect(newTaskFormView(ROSTER, b, "team-1", "task-2").draft.parent).toBe("");
    expect(newTaskFormView(ROSTER, b, "team-1", "task-9").draft.parent).toBe("");
  });
});

describe("newTaskFormView", () => {
  it("offers the pool first, then the roster, and says which addresses teammates use", () => {
    const view = newTaskFormView(ROSTER, null, null, null);
    expect(view.assigneeOptions.map((o) => o.value)).toEqual(["", "lead", "impl-1", "impl-2"]);
    expect(view.addressHint).toContain("lead · impl-1 · impl-2");
    expect(newTaskFormView([], null, null, null).addressHint).toContain("unassigned");
    expect(newTaskFormView([], null, null, null).statusOptions).toEqual([
      { value: "todo", label: "To do" },
      { value: "backlog", label: "Backlog" },
    ]);
  });
});
