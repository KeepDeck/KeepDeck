import { describe, expect, it } from "vitest";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { formNow, newTaskFormViewOf } from "./newTaskFormView";
import { heldAt } from "./published.test-support";

const ROSTER = ["lead", "impl-1", "impl-2"];

describe("what the form shows for its draft now", () => {
  const measured = (kept: number, problem: Measure["problem"] = null): Measure => ({ kept, cap: 120, problem });
  const BLANK = measured(0, { kind: "blank", field: "title" });
  const LONG = measured(130, { kind: "field-cap", field: "title", length: 130, max: 120 });
  const now = (form: Partial<Parameters<typeof formNow>[0]>) =>
    formNow({ draft: { kind: "task" }, underEpic: ["task"], title: measured(7), body: measured(0), titleTouched: true, sending: false, ...form });

  it("untouched and empty: Create waits, and the title says why in a quiet tone", () => {
    expect(now({ title: BLANK, titleTouched: false })).toMatchObject({
      canCreate: false,
      titleProblem: { text: "Title must not be blank", className: "tasks__field-problem tasks__field-problem--quiet" },
      titleCount: { text: "0/120" },
    });
  });

  it("untouched but over the limit, as a title kept from before may be: said as an error", () => {
    expect(now({ title: LONG, titleTouched: false }).titleProblem?.className).toBe("tasks__field-problem");
  });

  it("typed and empty again, or over the limit: Create waits, and the title says why", () => {
    expect(now({ title: BLANK })).toMatchObject({ canCreate: false, titleProblem: { text: "Title must not be blank", className: "tasks__field-problem" } });
    const long = now({ title: LONG });
    expect(long).toMatchObject({ canCreate: false, titleCount: { text: "130/120", className: "tasks__count tasks__count--over" } });
    expect(long.titleProblem?.text).toBe("Title is 130 characters — at most 120; shorten it by 10");
  });

  it("creates once both are measured with no problem, never before", () => {
    expect(now({})).toEqual({
      titleCount: { text: "7/120", className: "tasks__count" },
      titleProblem: null,
      bodyCount: { text: "0/120", className: "tasks__count" },
      epicShown: true,
      canCreate: true,
      busy: false,
    });
    expect(now({ title: null })).toMatchObject({ canCreate: false, titleCount: null, titleProblem: null });
    expect(now({ body: null })).toMatchObject({ canCreate: false, bodyCount: null });
    expect(now({ body: LONG }).canCreate).toBe(false);
  });

  it("is busy while the task is on its way", () => {
    expect(now({ sending: true })).toMatchObject({ canCreate: false, busy: true });
  });

  it("asks for an epic only for a kind that goes under one", () => {
    expect(now({ draft: { kind: "epic" } }).epicShown).toBe(false);
  });
});

describe("the new-task form over what the board publishes", () => {
  it("offers the board's kinds, priorities and start statuses, and the epics it says new work may go under", () => {
    // Life 3 at 4: the epic task-6 is open, and team-1's new work may go under it.
    const { board } = heldAt(3, 4);
    const view = newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, "task-6");
    expect(view.kindOptions).toEqual([{ value: "task", label: "Task" }, { value: "epic", label: "Epic" }]);
    expect(view.kindOptions.map((option) => option.value)).toEqual(board.facts.kinds);
    expect(view.priorityOptions.map((option) => option.value)).toEqual(board.facts.priorities);
    expect(view.statusOptions.map((option) => option.value)).toEqual(board.facts.createStatuses);
    expect(view.picksEpic({ parent: "" })).toBe(true);
    expect(view.picked(view.draft)).toEqual({ epic: "task-6 · Ship the docs", assignee: "unassigned" });
    expect(view.picked({ parent: "", assignee: "impl-1" })).toEqual({ epic: "No epic", assignee: "impl-1" });
    expect(view.draft).toMatchObject({ parent: "task-6", priority: board.facts.defaultPriority });
    expect(view.bodyPlaceholder).toBe("What to do — markdown. Up to 8,192 characters");
  });

  it("opens under no epic when the one it was asked in takes no new work, is not on the board, or the team has none", () => {
    const { board } = heldAt(3, 4);
    expect(newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, "task-4").draft.parent).toBe("");
    expect(newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, "task-9").draft.parent).toBe("");
    // The team has none to offer: words, until the draft holds one picked
    // before — then it can still be put back to none.
    const none = newTaskFormViewOf(ROSTER, board, { id: "team-9", name: "Docs" }, null);
    expect(none.picksEpic({ parent: "" })).toBe(false);
    expect(none.picksEpic({ parent: "task-6" })).toBe(true);
    expect(none.palette("epic", { parent: "task-6", assignee: "" }).sections.flatMap((section) => section.items.map((row) => row.value))).toEqual(["task-6", ""]);
  });

  it("says which addresses teammates use, and names the start statuses", () => {
    const { board } = heldAt(3, 4);
    const view = newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, null);
    expect(view.addressHint).toBe("The addresses teammates use: lead · impl-1 · impl-2. Assigning tells no one either.");
    expect(newTaskFormViewOf([], board, { id: "team-1", name: "Docs" }, null).addressHint).toContain("unassigned");
    expect(view.statusOptions).toEqual([
      { value: "todo", label: "To do" },
      { value: "backlog", label: "Backlog" },
    ]);
  });
});
