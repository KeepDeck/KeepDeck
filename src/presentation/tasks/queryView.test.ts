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
  isOf,
  matchesQuery,
  nothingFoundOf,
  queryShowing,
  queryToolbarView,
  withLabel,
  type Narrowing,
  type TaskQuery,
} from "./queryView";
import { BOARD_ORDER } from "./words";

describe("the order within a status, as the board publishes it", () => {
  it("keeps open work in the team's queue, one the queue does not name last, and closed work the last closed first, whatever was edited since", () => {
    // Life 2 at 19: task-1, task-4, task-5, all to do, queued in that order.
    const { snapshot, board } = heldAt(2, 19);
    const { open } = board.facts;
    const queue = board.queue;
    expect(queue).toEqual(["task-1", "task-4", "task-5"]);
    expect([...snapshot.tasks].reverse().sort(compareViewsInStatus("todo", open, queue)).map((view) => view.head.id)).toEqual(queue);
    expect([...snapshot.tasks].sort(compareViewsInStatus("todo", open, ["task-5"])).map((view) => view.head.id)).toEqual(["task-5", "task-1", "task-4"]);
    const closed = snapshot.tasks.map((view, at) => ({ ...view, head: { ...view.head, status: "done" as const, updated: [90, 50, 60][at] ?? 0, moved: { ...view.head.moved, at: [10, 30, 30][at] ?? 0 } } }));
    expect(closed.sort(compareViewsInStatus("done", open, queue)).map((view) => view.head.id)).toEqual(["task-4", "task-5", "task-1"]);
  });

  it("orders an epic's tasks by the list's groups, then as within each", () => {
    // Life 2 at 19: task-1, task-4, task-5, queued in that order.
    const { snapshot, board } = heldAt(2, 19);
    const { open } = board.facts;
    const one = present(snapshot.tasks[0], "a task");
    const task = (id: string, status: TaskStatus, at = 0) => ({ ...one, head: { ...one.head, id, status, moved: { ...one.head.moved, at } } });
    const tasks = [...BOARD_ORDER].reverse().flatMap((status) => [task(`${status}-2`, status, 10), task(`${status}-1`, status, 20)]);
    const queue = BOARD_ORDER.flatMap((status) => [`${status}-1`, `${status}-2`]);
    expect(tasks.sort(byGroupThenQueue(BOARD_ORDER, open, queue)).map((view) => view.head.id)).toEqual(queue);
  });

  it("filters a published task by its labels", () => {
    const { snapshot } = heldAt(1, 12 - 1);
    const labelled = snapshot.tasks.find((view) => view.head.labels.includes("docs"));
    expect(labelled && matchesQuery(labelled, { label: "docs", assignee: null, found: null })).toBe(true);
    expect(nothingFoundOf(snapshot.tasks, { label: "nowhere", assignee: null, found: null }, "")).toBe("No task has the label nowhere");
  });
});

describe("the tracker's one set", () => {
  it("narrows to one label and one assignee, or nobody's, together with what was found — nothing by default", () => {
    const all = [
      { id: "task-1", labels: ["ui"], assignee: "impl-1" },
      { id: "task-2", labels: ["ui", "docs"], assignee: null },
      { id: "task-3", labels: [], assignee: "gone-1" },
    ].map((head) => ({ head, facts: { epicTasks: null } }));
    const found = (...ids: string[]) => new Map(ids.map((id) => [id, { id, number: false, title: [], snippet: null }]));
    const shown = (q: Narrowing) => all.filter((t) => matchesQuery(t, q)).map((t) => t.head.id);
    expect(shown(NOT_NARROWED)).toEqual(["task-1", "task-2", "task-3"]);
    expect(shown({ label: "ui", assignee: null, found: null })).toEqual(["task-1", "task-2"]);
    expect(shown({ label: null, assignee: { role: "impl-1" }, found: null })).toEqual(["task-1"]);
    expect(shown({ label: null, assignee: { role: null }, found: null })).toEqual(["task-2"]);
    // One who left the team has their tasks still.
    expect(shown({ label: null, assignee: { role: "gone-1" }, found: null })).toEqual(["task-3"]);
    expect(shown({ label: "docs", assignee: { role: "impl-1" }, found: null })).toEqual([]);
    expect(shown({ label: null, assignee: { role: "impl-1" }, found: found("task-2", "task-3") })).toEqual([]);
  });

  it("takes off each filter that hides a task just made, and leaves the rest", () => {
    const made = { head: { id: "task-9", labels: ["docs"], assignee: null }, facts: { epicTasks: null } };
    const query: TaskQuery = { label: "docs", assignee: { role: null }, text: "ship" };
    const showing = (over: Partial<TaskQuery>, found: boolean | null = true) => queryShowing({ ...query, ...over }, made, { text: "ship", found });
    expect(showing({})).toEqual(query);
    expect(showing({ label: "ui" })).toEqual({ ...query, label: null });
    expect(showing({ assignee: { role: "impl-1" } })).toEqual({ ...query, assignee: null });
    expect(showing({}, false)).toEqual({ ...query, text: "" });
    // Not answered, or another text by now: nobody knows that it hides it.
    expect(showing({}, null)).toEqual(query);
    expect(showing({ text: "ship it" }, false)).toEqual({ ...query, text: "ship it" });
  });

  it("counts an epic nobody holds as free work only while it has no tasks", () => {
    const counts = { backlog: 0, todo: 0, "in-progress": 0, blocked: 0, review: 0, done: 0, cancelled: 0 };
    const epic = (assignee: string | null, over: Partial<typeof counts>) => ({
      head: { assignee },
      facts: { epicTasks: { counts: { ...counts, ...over }, progress: { done: 0, open: 0, cancelled: 0 }, admitsWork: true } },
    });
    expect([epic(null, {}), epic(null, { todo: 1 }), epic(null, { done: 2 })].map((task) => isOf(task, null))).toEqual([true, false, false]);
    expect(isOf(epic("lead", { todo: 1 }), "lead")).toBe(true);
  });
});

describe("queryToolbarView — the filters as the toolbar draws them", () => {
  it("shows each filter set as a chip that takes it off — nothing while none is", () => {
    expect(queryToolbarView(NO_QUERY, ["ui"]).chips).toEqual([]);
    expect(queryToolbarView({ label: "ui", assignee: { role: "impl-1" }, text: "" }, ["ui"]).chips).toEqual([
      { text: "assignee: impl-1 ✕", clear: "assignee: impl-1, show everyone's", off: { assignee: null } },
      { text: "label: ui ✕", clear: "label: ui, show every label", off: { label: null } },
    ]);
    expect(queryToolbarView({ ...NO_QUERY, assignee: { role: null } }, []).chips[0]?.text).toBe("assignee: unassigned ✕");
  });

  it("offers a filter while there is one more to set", () => {
    const offered = (query: Partial<TaskQuery>, labels: string[]) => queryToolbarView({ ...NO_QUERY, ...query }, labels).add;
    expect([offered({}, ["ui"]), offered({ label: "ui" }, ["ui"]), offered({ assignee: { role: null } }, ["ui"]), offered({}, [])]).toEqual(Array(4).fill("+ filter"));
    expect(offered({ label: "ui", assignee: { role: null } }, ["ui"])).toBeNull();
    // A team with no label has none to set.
    expect(offered({ assignee: { role: "impl-1" } }, [])).toBeNull();
  });

  it("narrows to a clicked label, and widens again on the same one", () => {
    expect(withLabel(NO_QUERY, "ui")).toEqual({ label: "ui", assignee: null, text: "" });
    expect(withLabel({ label: "ui", assignee: null, text: "" }, "ui")).toEqual({ label: null, assignee: null, text: "" });
    expect(withLabel({ label: "ui", assignee: null, text: "" }, "bell")).toEqual({ label: "bell", assignee: null, text: "" });
    // The text stays: the two narrow together.
    expect(withLabel({ label: null, assignee: null, text: "bell" }, "ui")).toEqual({ label: "ui", assignee: null, text: "bell" });
  });

  it("is something to clear once a filter or a text is set, answered or not", () => {
    expect([NO_QUERY, { label: "ui", assignee: null, text: "" }, { label: null, assignee: null, text: "l" }, { ...NO_QUERY, assignee: { role: null } }].map(isQuery)).toEqual([false, true, true, true]);
  });

  it("finds nothing only when something narrows and no task gets through, and says what was looked for", () => {
    const tasks = [{ head: { id: "task-1", labels: ["ui"], assignee: "impl-1" }, facts: { epicTasks: null } }];
    const found = (...ids: string[]) => new Map(ids.map((id) => [id, { id, number: false, title: [], snippet: null }]));
    expect(nothingFoundOf(tasks, NOT_NARROWED, "")).toBeNull();
    expect(nothingFoundOf([], NOT_NARROWED, "")).toBeNull();
    expect(nothingFoundOf(tasks, { label: "ui", assignee: null, found: found("task-1") }, "bell")).toBeNull();
    expect(nothingFoundOf(tasks, { label: "bell", assignee: null, found: null }, "")).toBe("No task has the label bell");
    expect(nothingFoundOf(tasks, { label: null, assignee: null, found: found() }, "zz")).toBe("No task matches “zz”");
    expect(nothingFoundOf(tasks, { label: "docs", assignee: null, found: found("task-1") }, "bell")).toBe("No task matches “bell” with the label docs");
    const impl2 = { label: null, assignee: { role: "impl-2" }, found: null };
    expect(nothingFoundOf(tasks, { ...impl2, assignee: { role: "impl-1" } }, "")).toBeNull();
    expect(nothingFoundOf(tasks, impl2, "")).toBe("No task of impl-2");
    expect(nothingFoundOf(tasks, { ...impl2, assignee: { role: null } }, "")).toBe("No unassigned task");
    expect(nothingFoundOf(tasks, { label: "ui", assignee: { role: "impl-2" }, found: found() }, "zz")).toBe("No task of impl-2 matches “zz” with the label ui");
  });
});
