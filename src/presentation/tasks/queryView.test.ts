import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { heldAt } from "./published.test-support";
import {
  NOT_NARROWED,
  NO_QUERY,
  byGroupThenQueue,
  compareViewsInStatus,
  isQuery,
  matchesQuery,
  nothingFoundOf,
  queryToolbarView,
  withLabel,
  type Narrowing,
} from "./queryView";
import { BOARD_ORDER } from "./words";

describe("the order within a status, as the board publishes it", () => {
  it("keeps open work in the team's queue, one the queue does not name last, and closed work newest first", () => {
    // Life 2 at 19: task-1, task-4, task-5, all to do, queued in that order.
    const { snapshot, board } = heldAt(2, 19);
    const { open } = board.facts;
    const queue = board.teams["team-1"]?.queue ?? [];
    expect(queue).toEqual(["task-1", "task-4", "task-5"]);
    expect([...snapshot.tasks].reverse().sort(compareViewsInStatus("todo", open, queue)).map((view) => view.head.id)).toEqual(queue);
    expect([...snapshot.tasks].sort(compareViewsInStatus("todo", open, ["task-5"])).map((view) => view.head.id)).toEqual(["task-5", "task-1", "task-4"]);
    const closed = snapshot.tasks.map((view, at) => ({ ...view, head: { ...view.head, status: "done" as const, updated: [10, 30, 30][at] ?? 0 } }));
    expect(closed.sort(compareViewsInStatus("done", open, queue)).map((view) => view.head.id)).toEqual(["task-4", "task-5", "task-1"]);
  });

  it("orders an epic's tasks by the list's groups, then as within each", () => {
    // Life 2 at 19: task-1, task-4, task-5, queued in that order.
    const { snapshot, board } = heldAt(2, 19);
    const { open } = board.facts;
    const one = present(snapshot.tasks[0], "a task");
    const task = (id: string, status: TaskStatus, updated = 0) => ({ ...one, head: { ...one.head, id, status, updated } });
    const tasks = [...BOARD_ORDER].reverse().flatMap((status) => [task(`${status}-2`, status, 10), task(`${status}-1`, status, 20)]);
    const queue = BOARD_ORDER.flatMap((status) => [`${status}-1`, `${status}-2`]);
    expect(tasks.sort(byGroupThenQueue(open, queue)).map((view) => view.head.id)).toEqual(queue);
  });

  it("filters a published task by its labels", () => {
    const { snapshot } = heldAt(1, 12 - 1);
    const labelled = snapshot.tasks.find((view) => view.head.labels.includes("docs"));
    expect(labelled && matchesQuery(labelled.head, { label: "docs", found: null })).toBe(true);
    expect(nothingFoundOf(snapshot.tasks.map((view) => view.head), { label: "nowhere", found: null }, "")).toBe("No task has the label nowhere");
  });
});

describe("the tracker's one set", () => {
  it("narrows to one label — nothing by default", () => {
    const all = [
      { id: "task-1", labels: ["ui"] },
      { id: "task-2", labels: ["ui", "docs"] },
      { id: "task-3", labels: [] },
    ];
    const shown = (q: Narrowing) => all.filter((t) => matchesQuery(t, q)).map((t) => t.id);
    expect(shown(NOT_NARROWED)).toEqual(["task-1", "task-2", "task-3"]);
    expect(shown({ label: "ui", found: null })).toEqual(["task-1", "task-2"]);
  });
});

describe("queryToolbarView — the filters as the toolbar draws them", () => {
  it("shows the narrowing label as a chip that clears it — nothing while none narrows", () => {
    expect(queryToolbarView(NO_QUERY, ["ui"]).label).toBeNull();
    expect(queryToolbarView({ label: "ui", text: "" }, ["ui"]).label).toEqual({
      text: "label: ui ✕",
      clear: "label: ui, show every label",
    });
  });

  it("offers a filter while none narrows, on a team with a label to narrow to", () => {
    expect(queryToolbarView(NO_QUERY, ["ui"]).add).toBe("+ filter");
    expect(queryToolbarView({ label: "ui", text: "" }, ["ui"]).add).toBeNull();
    expect(queryToolbarView(NO_QUERY, []).add).toBeNull();
  });

  it("narrows to a clicked label, and widens again on the same one or a clear", () => {
    expect(withLabel(NO_QUERY, "ui")).toEqual({ label: "ui", text: "" });
    expect(withLabel({ label: "ui", text: "" }, "ui")).toEqual({ label: null, text: "" });
    expect(withLabel({ label: "ui", text: "" }, "bell")).toEqual({ label: "bell", text: "" });
    expect(withLabel({ label: "ui", text: "" }, null)).toEqual({ label: null, text: "" });
    // The text stays: the two narrow together.
    expect(withLabel({ label: null, text: "bell" }, "ui")).toEqual({ label: "ui", text: "bell" });
  });

  it("is something to clear once a label or a text is set, answered or not", () => {
    expect([NO_QUERY, { label: "ui", text: "" }, { label: null, text: "l" }].map(isQuery)).toEqual([false, true, true]);
  });

  it("finds nothing only when something narrows and no task gets through, and says what was looked for", () => {
    const tasks = [{ id: "task-1", labels: ["ui"] }];
    const found = (...ids: string[]) => new Map(ids.map((id) => [id, { id, number: false, title: [], snippet: null }]));
    expect(nothingFoundOf(tasks, NOT_NARROWED, "")).toBeNull();
    expect(nothingFoundOf([], NOT_NARROWED, "")).toBeNull();
    expect(nothingFoundOf(tasks, { label: "ui", found: found("task-1") }, "bell")).toBeNull();
    expect(nothingFoundOf(tasks, { label: "bell", found: null }, "")).toBe("No task has the label bell");
    expect(nothingFoundOf(tasks, { label: null, found: found() }, "zz")).toBe("No task matches “zz”");
    expect(nothingFoundOf(tasks, { label: "docs", found: found("task-1") }, "bell")).toBe("No task matches “bell” with the label docs");
  });
});
