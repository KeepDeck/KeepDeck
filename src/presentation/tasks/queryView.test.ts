import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { heldAt } from "./published.test-support";
import {
  NO_QUERY,
  byGroupThenQueue,
  compareViewsInStatus,
  findsNothing,
  matchesQuery,
  queryToolbarView,
  withLabel,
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
    expect(labelled && matchesQuery(labelled.head, { label: "docs" })).toBe(true);
    expect(findsNothing(snapshot.tasks.map((view) => view.head), { label: "nowhere" })).toBe(true);
  });
});

describe("the tracker's one set", () => {
  it("narrows to one label — nothing by default", () => {
    const all = [
      { id: "task-1", labels: ["ui"] },
      { id: "task-2", labels: ["ui", "docs"] },
      { id: "task-3", labels: [] },
    ];
    const shown = (q: typeof NO_QUERY) => all.filter((t) => matchesQuery(t, q)).map((t) => t.id);
    expect(shown(NO_QUERY)).toEqual(["task-1", "task-2", "task-3"]);
    expect(shown({ label: "ui" })).toEqual(["task-1", "task-2"]);
  });
});

describe("queryToolbarView — the filters as the toolbar draws them", () => {
  it("shows the narrowing label as a chip that clears it — nothing while none narrows", () => {
    expect(queryToolbarView(NO_QUERY, ["ui"]).label).toBeNull();
    expect(queryToolbarView({ label: "ui" }, ["ui"]).label).toEqual({
      text: "label: ui ✕",
      clear: "label: ui, show every label",
    });
  });

  it("offers a filter while none narrows, on a team with a label to narrow to", () => {
    expect(queryToolbarView(NO_QUERY, ["ui"]).add).toBe("+ filter");
    expect(queryToolbarView({ label: "ui" }, ["ui"]).add).toBeNull();
    expect(queryToolbarView(NO_QUERY, []).add).toBeNull();
  });

  it("narrows to a clicked label, and widens again on the same one or a clear", () => {
    expect(withLabel(NO_QUERY, "ui")).toEqual({ label: "ui" });
    expect(withLabel({ label: "ui" }, "ui")).toEqual({ label: null });
    expect(withLabel({ label: "ui" }, "bell")).toEqual({ label: "bell" });
    expect(withLabel({ label: "ui" }, null)).toEqual({ label: null });
  });

  it("finds nothing only when something narrows and no task gets through", () => {
    const tasks = [{ labels: ["ui"] }];
    expect(findsNothing(tasks, NO_QUERY)).toBe(false);
    expect(findsNothing([], NO_QUERY)).toBe(false);
    expect(findsNothing(tasks, { label: "ui" })).toBe(false);
    expect(findsNothing(tasks, { label: "bell" })).toBe(true);
  });
});
