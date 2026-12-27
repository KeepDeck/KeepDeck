import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { taskByKey } from "./boardView";
import { emptyDraft } from "./formDraft";
import { formNow, newTaskFormViewOf } from "./newTaskFormView";
import type { ArtifactsRegistry } from "./taskDetailView";
import { heldAt } from "./published.test-support";

const ROSTER = ["lead", "impl-1", "impl-2"];
const NOTHING: ArtifactsRegistry = { kind: "read", artifacts: [] };
const EMPTY = emptyDraft("normal");
/** A draft in the epic of life 3 at 4. */
const UNDER_ONE = { ...EMPTY, parent: "task-6" };

describe("what the form shows for its draft now", () => {
  const measured = (kept: number, problem: Measure["problem"] = null): Measure => ({ kept, cap: 120, problem });
  const BLANK = measured(0, { kind: "blank", field: "title" });
  const LONG = measured(130, { kind: "field-cap", field: "title", length: 130, max: 120 });
  const now = (form: Partial<Parameters<typeof formNow>[0]>) =>
    formNow({ title: measured(7), body: measured(0), titleTouched: true, sending: false, ...form });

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
});

describe("the new-task form over what the board publishes", () => {
  it("offers the board's priorities and start statuses, and the tasks it says new work may go under", () => {
    // Life 3 at 4: every task of team-1 is open, and its new work may go under each.
    const { board } = heldAt(3, 4);
    const view = newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, NOTHING);
    expect(view.title).toBe("New task · Docs");
    expect(view.priorityOptions.map((option) => option.value)).toEqual(board.facts.priorities);
    expect(view.statusOptions.map((option) => option.value)).toEqual(board.facts.createStatuses);
    expect(view.picksParent({ parent: "" })).toBe(true);
    // A task with none under it as well as one with some: any open task may be the parent.
    const listed = view.palette("parent", EMPTY).sections.flatMap((section) => section.items.map((row) => row.value)).filter((value) => value !== "");
    expect([...listed].sort()).toEqual(["task-1", "task-3", "task-4", "task-5", "task-6"]);
    expect(view.picked(UNDER_ONE)).toEqual({ parent: "task-6 · Ship the docs", assignee: "unassigned", label: "none", "blocked-by": "none", artifact: "none" });
    expect(view.picked({ ...EMPTY, assignee: "impl-1" })).toMatchObject({ parent: "No parent", assignee: "impl-1" });
    expect(view.bodyPlaceholder).toBe("What to do — markdown. Up to 8,192 characters");
  });

  it("keeps a saved role with its own team when another has the same address", () => {
    const { board } = heldAt(3, 4);
    const api = newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "API" }, NOTHING);
    const web = newTaskFormViewOf(ROSTER, board, { id: "team-2", name: "Web" }, NOTHING);
    const draft = api.pick(EMPTY, "assignee", "lead", false);
    expect(web.read(draft)).toMatchObject({ draft: { assignee: "" }, leftOut: { assignee: "lead was selected for a different team" } });
    expect(api.read(draft).draft.assignee).toBe("lead");
  });

  it("shows a kept draft without what the board does not take now, and says so under the field", () => {
    const { board } = heldAt(3, 4);
    const registry: ArtifactsRegistry = { kind: "read", artifacts: [{ id: "plan", title: "The plan", versionCount: 1, updatedAt: 0 }] };
    const view = newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, registry);
    const whole = { ...UNDER_ONE, title: "Fix the index", assignee: "impl-1", blockedBy: ["task-1"], artifacts: ["plan"] };
    expect(view.read(whole)).toEqual({ draft: whole, leftOut: {} });
    // task-4 takes no new work now, task-9 is on no board.
    const full = present(taskByKey(board, "task-4"), "task-4");
    const taking = { ...board, tasks: { ...board.tasks, [full.head.uid]: { ...full, facts: { ...full.facts, admitsWork: false } } } };
    const stale = { ...whole, parent: "task-4", assignee: "impl-9", blockedBy: ["task-1", "task-9"], artifacts: ["gone"] };
    expect(newTaskFormViewOf(ROSTER, taking, { id: "team-1", name: "Docs" }, registry).read(stale)).toEqual({
      draft: { ...whole, parent: "", assignee: "", artifacts: [] },
      leftOut: {
        parent: "task-4 takes no new work any more",
        assignee: "impl-9 is not on this team",
        "blocked-by": "task-9 is no longer on the board",
        artifact: "gone is gone from the workspace",
      },
    });
    // A blocker closed since it was picked: life 3 at 4 with task-1 done.
    const closed = { ...board, tasks: Object.fromEntries(Object.entries(board.tasks).map(([uid, task]) => [uid, task.head.id === "task-1" ? { ...task, head: { ...task.head, status: "done" as const } } : task])) };
    expect(newTaskFormViewOf(ROSTER, closed, { id: "team-1", name: "Docs" }, registry).read(whole)).toEqual({
      draft: { ...whole, blockedBy: [] },
      leftOut: { "blocked-by": "task-1 is closed" },
    });
    // A project link survives a change of team, a role address does not.
    const picked = view.pick(whole, "assignee", "impl-1", false);
    const other = newTaskFormViewOf(ROSTER, board, { id: "team-9", name: "Web" }, registry);
    expect(other.read(picked).draft).toEqual({ ...picked, assignee: "" });
  });

  it("leaves the artifacts of a draft alone until the workspace's are read", () => {
    const { board } = heldAt(3, 4);
    const kept = { ...EMPTY, artifacts: ["plan"] };
    expect(newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, { kind: "reading" }).read(kept)).toEqual({ draft: kept, leftOut: {} });
  });

  it("is plain words for the parent on a project that has none to offer, until the draft holds one", () => {
    const { board } = heldAt(3, 4);
    const none = newTaskFormViewOf(ROSTER, { ...board, tasks: {} }, { id: "team-9", name: "Docs" }, NOTHING);
    expect(none.picksParent({ parent: "" })).toBe(false);
    expect(none.picksParent({ parent: "task-6" })).toBe(true);
    expect(none.palette("parent", { ...EMPTY, parent: "task-6" }).sections.flatMap((section) => section.items.map((row) => row.value))).toEqual([""]);
  });

  it("says which addresses teammates use, and names the start statuses", () => {
    const { board } = heldAt(3, 4);
    const view = newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, NOTHING);
    expect(view.addressHint).toBe("The addresses teammates use: lead · impl-1 · impl-2. Assigning tells no one either.");
    expect(newTaskFormViewOf([], board, { id: "team-1", name: "Docs" }, NOTHING).addressHint).toContain("unassigned");
    expect(view.statusOptions).toEqual([
      { value: "todo", label: "To do" },
      { value: "backlog", label: "Backlog" },
    ]);
  });

  describe("the labels, the blockers and the artifacts of a task not made yet", () => {
    // Life 3 at 4: task-1 is under the epic task-6, task-4 and task-5 under none.
    const { board } = heldAt(3, 4);
    const registry: ArtifactsRegistry = { kind: "read", artifacts: [{ id: "kd-tasks", title: "KeepDeck Tasks", versionCount: 1, updatedAt: 0 }, { id: "plan", title: "The plan", versionCount: 1, updatedAt: 0 }] };
    const view = newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, registry);
    const shape = (sections: readonly { title: string; items: readonly { value: string; chosen?: boolean }[] }[]) =>
      sections.map((section) => [section.title, ...section.items.map((row) => `${row.value}${row.chosen ? "*" : ""}`)]);

    it("are what the draft holds, in each field's words", () => {
      const draft = { ...UNDER_ONE, labels: ["docs", "copy-edit"], blockedBy: ["task-4"], artifacts: ["kd-tasks", "gone"] };
      expect(view.picked(draft)).toMatchObject({ label: "docs, copy-edit", "blocked-by": "task-4 · Another's task", artifact: "KeepDeck Tasks, gone" });
      expect(view.picked({ ...draft, blockedBy: ["task-4", "task-1"] })["blocked-by"]).toBe("task-4, task-1");
    });

    it("are marked by the draft, a new label going into it as the board would keep it", () => {
      const typed = { of: "Copy Edit", kept: "copy-edit", problem: null };
      const labels = view.palette("label", { ...UNDER_ONE, labels: ["docs"] }, { typed });
      expect(shape(labels.sections)[0]).toEqual(["On the task · 1 of 5", "docs*"]);
      expect(labels.made?.row).toMatchObject({ value: "copy-edit", name: "Create label “copy-edit”" });
      expect(shape(view.palette("artifact", { ...UNDER_ONE, artifacts: ["plan"] }).sections)).toEqual([["Attached", "plan*"], ["The workspace's artifacts", "kd-tasks"]]);
    });

    it("wait on what the board offers for the parent picked, its other subtasks first, and on nothing until it said", () => {
      expect(view.palette("blocked-by", UNDER_ONE)).toMatchObject({ read: false, sections: [] });
      const offered = { blockers: ["task-1", "task-4", "task-5"] };
      const draft = { ...UNDER_ONE, blockedBy: ["task-5"] };
      expect(shape(view.palette("blocked-by", draft, offered).sections)).toEqual([["Waits on", "task-5*"], ["Under the same parent", "task-1"], ["The rest of the project", "task-4"]]);
      expect([view.parentOf(UNDER_ONE), view.parentOf(EMPTY)]).toEqual(["task-6", null]);
      expect(shape(view.palette("blocked-by", EMPTY, offered).sections)).toEqual([["Project tasks", "task-1", "task-4", "task-5"]]);
    });

    it("say where no artifact can be attached, and why, unless one is", () => {
      const off = newTaskFormViewOf(ROSTER, board, { id: "team-1", name: "Docs" }, { kind: "off" });
      expect(off.attachEmpty(EMPTY)?.text).toBe("Artifacts are off");
      expect(off.attachEmpty({ ...EMPTY, artifacts: ["plan"] })).toBeNull();
      expect(view.attachEmpty(UNDER_ONE)).toBeNull();
    });
  });
});
