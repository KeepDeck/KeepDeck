import { describe, expect, it } from "vitest";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { HeldBoard } from "./boardView";
import { editedAt, heldAt, type TaskEdit } from "./published.test-support";
import {
  LIST_HEAD_ESTIMATE_PX,
  LIST_ROW_ESTIMATE_PX,
  headingOf,
  isListHeading,
  listHeadingClassName,
  listItemEstimate,
  listItemKey,
  listViewOf,
  epicFoldsAfterOn,
  rowInFlightOf,
  groupDropClassName,
  listHeadingDropClassName,
  listRowClassName,
  rowStepOf,
  stepRow,
  type GroupEdge,
  type ListItem,
  type ListRow,
} from "./listView";
import { NO_QUERY, type TaskQuery } from "./queryView";
import { IDLE, rowGrip, type DragState } from "./rowDrag";
import { BOARD_ORDER, EPIC_FOLD_WORDS } from "./words";
import { present } from "@keepdeck/plugin-api/testing";

const NOW = 100_000;
const NOTHING = new Set<never>();

/** The list of team-1's tasks, laid out as the dialog lays it out. */
function listOf(
  { tasks, board }: { tasks: readonly TaskView[]; board: HeldBoard },
  view: { query?: TaskQuery; folded?: ReadonlySet<string>; openId?: string | null; foldedEpics?: ReadonlySet<string> } = {},
): ListItem[] {
  return listViewOf(tasks, board, "team-1", NOW, view.query ?? NO_QUERY, view.folded ?? NOTHING, view.openId ?? null, view.foldedEpics ?? NOTHING);
}

/** Life 3 at 13 — task-1 done, task-4, task-5 and task-7 to do, the epic
 * task-6 — with the epic's tasks let go of it and spread over the ladder:
 * task-7 blocked, task-5 in review. Queued task-7, task-1, task-4, task-6,
 * task-5. */
function spread(edits: Record<string, TaskEdit> = {}) {
  return editedAt(3, 13, {
    "task-1": { epic: null },
    "task-7": { epic: null, head: { status: "blocked" } },
    "task-5": { head: { status: "review" } },
    ...edits,
  });
}

const keys = (items: readonly ListItem[]) => items.map(listItemKey);
const rowIn = (items: readonly ListItem[], key: string): ListRow => {
  const item = items.find((i) => i.key === key);
  if (!item || item.kind !== "row") throw new Error(`expected row ${key}`);
  return item;
};
const edgeIn = (items: readonly ListItem[], key: string): GroupEdge => present(items.find((i) => i.key === key), `the ${key} item`).edge;

describe("the list over what the board publishes", () => {
  const rows = (items: readonly ListItem[]) => items.flatMap((item) => (item.kind === "row" ? [`${item.status}:${item.key}:${item.lead}`] : []));
  const heads = (items: readonly ListItem[]) => Object.fromEntries(items.flatMap((item) => (item.kind === "head" && item.count > 0 ? [[item.status, item.count]] : [])));

  it("lays the team's tasks out in its queue, each epic with its tasks under it, closed ones too", () => {
    // Life 3: the epic task-6 holds task-1 — to do at 4, done at 10.
    for (const version of [4, 10]) {
      const { snapshot, board } = heldAt(3, version);
      const items = listOf({ tasks: snapshot.tasks, board });
      expect(rows(items), `at ${version}`).toEqual(["todo:task-4:none", "todo:task-6:fold", "todo:task-1:guide-end", "todo:task-5:none"]);
      expect(heads(items)).toEqual({ todo: 4 });
    }
  });

  it("hides a folded epic's tasks and counts them all the same", () => {
    const { snapshot, board } = heldAt(3, 4);
    const items = listOf({ tasks: snapshot.tasks, board }, { foldedEpics: new Set(["uid-epic"]) });
    expect(rows(items)).toEqual(["todo:task-4:none", "todo:task-6:fold", "todo:task-5:none"]);
    expect(heads(items)).toEqual({ todo: 4 });
  });

  it("draws the task in flight as its row, an epic with its fold", () => {
    const { board } = heldAt(3, 4);
    const drag = { kind: "dragging" as const, id: "task-6", x: 0, y: 0, grip: { width: 1, offsetX: 0, offsetY: 0 }, targets: new Set<never>() };
    expect(rowInFlightOf(drag, board, "team-1", NOW, NOTHING)).toMatchObject({ lead: "fold", line: { id: "task-6" } });
    expect(rowInFlightOf(drag, board, "team-2", NOW, NOTHING)).toBeNull();
    expect(rowInFlightOf({ kind: "idle" }, board, "team-1", NOW, NOTHING)).toBeNull();
  });

  it("keeps only the folds of epics still on the board", () => {
    const { board } = heldAt(3, 4);
    expect(epicFoldsAfterOn(["uid-gone"], "uid-epic", board)).toEqual(["uid-epic"]);
    expect(epicFoldsAfterOn(["uid-epic"], "uid-epic", board)).toEqual([]);
  });
});

describe("the team's tasks as one list", () => {
  it("heads each status in the board's column order, rows in the team's queue", () => {
    // To do holds task-4, task-5 and task-6: the snapshot has them in that
    // order, the queue as task-4, task-6, task-5 — only the queue gives the rows.
    const items = listOf(spread({ "task-5": { head: { status: "todo" } } }));
    expect(keys(items)).toEqual([
      "head:blocked",
      "task-7",
      "head:backlog",
      "head:todo",
      "task-4",
      "task-6",
      "task-5",
      "head:in-progress",
      "head:review",
      "head:done",
      "task-1",
      "head:cancelled",
    ]);
    // The seven groups, top to bottom, in the board order.
    expect(items.filter(isListHeading).map((h) => h.status)).toEqual([...BOARD_ORDER]);
  });

  it("heads every status even when the query leaves it empty, counting what it shows", () => {
    // `docs` labels task-1, task-4 and task-5.
    const items = listOf(spread(), { query: { label: "docs" } });
    expect(keys(items)).toEqual(["head:blocked", "head:backlog", "head:todo", "task-4", "head:in-progress", "head:review", "task-5", "head:done", "task-1", "head:cancelled"]);
    expect(items.find((i) => i.key === "head:review")).toMatchObject({ kind: "head", label: "Review", count: 1, folded: false });
    const empty = items[0];
    if (empty?.kind !== "head") throw new Error("the list does not start with a heading");
    expect(empty.count).toBe(0);
    expect(listHeadingClassName(empty)).toContain("tasks__group--empty");
  });

  it("folds a group to its heading alone — the heading stays, with the count of what it hides", () => {
    const items = listOf(spread(), { folded: new Set(["todo"]) });
    expect(keys(items)).toEqual(["head:blocked", "task-7", "head:backlog", "head:todo", "head:in-progress", "head:review", "task-5", "head:done", "task-1", "head:cancelled"]);
    expect(items.find((i) => i.key === "head:todo")).toMatchObject({ kind: "head", count: 2, folded: true });
  });

  it("marks the row of the open task, and only it", () => {
    const rows = listOf(spread(), { openId: "task-4" }).filter((i): i is ListRow => i.kind === "row");
    expect(rows.filter((r) => r.open).map((r) => [r.key, r.className.includes("tasks__row--open")])).toEqual([["task-4", true]]);
    expect(rows.filter((r) => r.className.includes("tasks__row--open"))).toHaveLength(1);
  });

  it("guesses a heading's and a row's height apart", () => {
    const [head, row] = listOf(spread());
    expect(listItemEstimate(head)).toBe(LIST_HEAD_ESTIMATE_PX);
    expect(listItemEstimate(row)).toBe(LIST_ROW_ESTIMATE_PX);
  });

  it("names the group any index is in — a heading heads itself; nothing before the first", () => {
    const items = listOf(spread());
    expect(headingOf(items, 0)?.status).toBe("blocked");
    expect(headingOf(items, 1)?.status).toBe("blocked");
    expect(headingOf(items, 2)?.status).toBe("backlog");
    expect(headingOf(items, 5)?.status).toBe("todo");
    expect(headingOf(items, 6)?.status).toBe("in-progress");
    expect(headingOf(items, 99)?.status).toBe("cancelled");
    expect(headingOf([], 0)).toBeNull();
    // A group starts at its heading, never at one of its rows.
    expect(isListHeading(items[0])).toBe(true);
    expect(isListHeading(items[1])).toBe(false);
    expect(isListHeading(items[2])).toBe(true);
  });

  it("dresses a heading in its status, folded or open", () => {
    expect(listHeadingClassName({ status: "review", folded: true, count: 2 })).toBe("tasks__group tasks__group--review tasks__group--folded");
    expect(listHeadingClassName({ status: "todo", folded: false, count: 1 })).toBe("tasks__group tasks__group--todo");
    expect(listHeadingClassName({ status: "todo", folded: false, count: 0 })).toBe("tasks__group tasks__group--todo tasks__group--empty");
  });

  it("dresses a cancelled row as cancelled, and no other", () => {
    const cancelled = (items: readonly ListItem[]) => items.flatMap((i) => (i.kind === "row" && i.className.includes("tasks__row--cancelled") ? [i.key] : []));
    const { snapshot, board } = heldAt(1, 9);
    expect(cancelled(listOf({ tasks: snapshot.tasks, board }))).toEqual([]);
    expect(cancelled(listOf(editedAt(1, 9, { "task-2": { head: { status: "cancelled" } } })))).toEqual(["task-2"]);
  });
});

describe("stepRow — J and K walk the tasks", () => {
  // The rows, top to bottom: task-7, task-4, task-6, task-5, task-1.
  const items = listOf(spread());

  it("starts at the first row, moves over headings, and stops at the ends", () => {
    expect(stepRow(items, null, 1)).toBe("task-7");
    expect(stepRow(items, "task-7", 1)).toBe("task-4");
    expect(stepRow(items, "task-6", 1)).toBe("task-5");
    expect(stepRow(items, "task-7", -1)).toBe("task-7");
    expect(stepRow(items, "task-1", 1)).toBe("task-1");
    expect(stepRow([], null, 1)).toBeNull();
    // No open row in the list: J starts at the top, K at the bottom.
    expect(stepRow(items, null, -1)).toBe("task-1");
    expect(stepRow(items, "task-9", -1)).toBe("task-1");
  });

  it("reads j as down, k as up, anything else as no step", () => {
    const key = (k: string, over: Partial<{ metaKey: boolean; ctrlKey: boolean; altKey: boolean; inField: boolean }> = {}) =>
      rowStepOf({ key: k, metaKey: false, ctrlKey: false, altKey: false, inField: false, ...over });
    expect(key("j")).toBe(1);
    expect(key("k")).toBe(-1);
    expect(key("J")).toBeNull();
    // A chord — with any of ⌘, Ctrl, Alt — is a shortcut's; a letter in a field is text.
    expect(key("j", { metaKey: true })).toBeNull();
    expect(key("j", { ctrlKey: true })).toBeNull();
    expect(key("j", { altKey: true })).toBeNull();
    expect(key("k", { inField: true })).toBeNull();
  });
});

describe("the list in a drag", () => {
  const items = listOf(spread());
  const dragging: DragState = { kind: "dragging", id: "task-4", x: 0, y: 0, grip: { width: 1, offsetX: 0, offsetY: 0 }, targets: new Set(["in-progress", "done"]) };

  it("knows each row's group — where a drop on it lands", () => {
    expect(rowIn(items, "task-7").status).toBe("blocked");
    expect(rowIn(items, "task-1").status).toBe("done");
  });

  it("lights only where the task will land, and dims where it may not go", () => {
    const at = (status: TaskStatus, edge: GroupEdge = "middle") => ({ status, edge });
    // A target the pointer is not over wears nothing.
    expect(groupDropClassName(at("done"), dragging, null)).toBeNull();
    expect(groupDropClassName(at("done"), dragging, "done")).toBe("tasks__drop--over tasks__drop-edge--middle");
    // Each item hands on its own edge of the frame.
    for (const edge of ["whole", "top", "bottom"] as const) {
      expect(groupDropClassName(at("done", edge), dragging, "done")).toBe(`tasks__drop--over tasks__drop-edge--${edge}`);
    }
    expect(groupDropClassName(at("review"), dragging, null)).toBe("tasks__drop--no");
    expect(groupDropClassName(at("done"), IDLE, null)).toBeNull();
  });

  it("frames the group under the pointer whole: its heading opens the frame, its last row closes it", () => {
    expect([edgeIn(items, "head:todo"), edgeIn(items, "task-4"), edgeIn(items, "task-6")]).toEqual(["top", "middle", "bottom"]);
    // One row: it alone closes the frame.
    expect([edgeIn(items, "head:done"), edgeIn(items, "task-1")]).toEqual(["top", "bottom"]);
    // No rows shown — empty, or folded: the heading is the whole frame.
    expect(edgeIn(items, "head:in-progress")).toBe("whole");
    expect(edgeIn(listOf(spread(), { folded: new Set(["todo"]) }), "head:todo")).toBe("whole");
  });

  it("frames what the query leaves shown: its last shown row closes the frame, none shown is the heading alone", () => {
    // To do holds task-4 and task-5, labelled, and task-6 between them, not;
    // done holds task-1, its label taken off.
    const labelled = listOf(spread({ "task-1": { epic: null, head: { labels: [] } }, "task-5": { head: { status: "todo" } } }), { query: { label: "docs" } });
    // Two shown of three: the second shown closes it.
    expect(labelled.filter((i) => i.kind === "row" && i.status === "todo").map((r) => [r.key, r.edge])).toEqual([
      ["task-4", "middle"],
      ["task-5", "bottom"],
    ]);
    expect(edgeIn(labelled, "head:todo")).toBe("top");
    // Done has a task, but none the query shows: its heading alone.
    expect(edgeIn(labelled, "head:done")).toBe("whole");
    // One shown: it alone closes the frame.
    const one = listOf(spread(), { query: { label: "docs" } });
    expect(one.filter((i) => i.kind === "row" && i.status === "todo").map((r) => r.edge)).toEqual(["bottom"]);
  });

  it("dims the row in flight and wears its group's part on every row and heading", () => {
    expect(listRowClassName(rowIn(items, "task-4"), dragging, null)).toContain("tasks__row--dragging");
    expect(listRowClassName(rowIn(items, "task-1"), dragging, "done")).toContain("tasks__drop--over");
    expect(listRowClassName(rowIn(items, "task-1"), IDLE, null)).toBe(rowIn(items, "task-1").className);
    const done = items.find((i) => i.key === "head:done");
    if (!done || done.kind !== "head") throw new Error("expected the done heading");
    expect(listHeadingDropClassName(done, dragging, null)).toBe("tasks__group tasks__group--done");
    expect(listHeadingDropClassName(done, dragging, "done")).toBe("tasks__group tasks__group--done tasks__drop--over tasks__drop-edge--top");
  });

  it("holds the row whole, where it was pressed", () => {
    expect(rowGrip({ left: 100, top: 50, width: 900 }, 700, 60)).toEqual({ width: 900, offsetX: 600, offsetY: 10 });
  });
});

describe("an epic with its tasks under it (B1)", () => {
  /** Life 3 at 13 — the epic task-6 holds task-7 and task-1 (done) — with
   * task-4 put under it too: task-7 and task-4 to do, queued in that
   * order; task-5 beside it. */
  const family = () => editedAt(3, 13, { "task-4": { epic: "task-6" } });

  it("stands the epic in its own group, every task under it one step in, by group then queue order — and none in its own group", () => {
    const items = listOf(family());
    expect(keys(items).filter((key) => !key.startsWith("head:"))).toEqual(["task-6", "task-7", "task-4", "task-1", "task-5"]);
    // The gutter is the row's own: the epic's fold, its tasks' guide — stopping at the last — nothing for the rest.
    expect(["task-6", "task-7", "task-4", "task-1", "task-5"].map((k) => rowIn(items, k).lead)).toEqual(["fold", "guide", "guide", "guide-end", "none"]);
    expect(["task-6", "task-7", "task-1", "task-5"].map((k) => rowIn(items, k).leadClassName)).toEqual([
      "tasks__row-lead",
      "tasks__row-lead tasks__row-lead--guide",
      "tasks__row-lead tasks__row-lead--guide tasks__row-lead--end",
      "tasks__row-lead",
    ]);
    // Every row of the group sits in it for a drop: the epic's status, a done task's too.
    expect(rowIn(items, "task-1").status).toBe("todo");
    expect(rowIn(items, "task-7").className).toContain("tasks__row--under-epic");
    expect(rowIn(items, "task-1").className).toContain("tasks__row--under-epic");
    expect(rowIn(items, "task-6").className).not.toContain("tasks__row--under-epic");
    // Its fold is kept by its uid: a task's id is per workspace, the folds are the app's.
    expect(rowIn(items, "task-6").fold).toEqual({ folded: false, label: EPIC_FOLD_WORDS.fold, uid: "uid-epic" });
    expect(rowIn(items, "task-7").fold).toBeNull();
    expect(rowIn(items, "task-5").edge).toBe("bottom");
    // A heading counts every row it holds: the epic, its three, and task-5.
    expect(items.find((i) => i.key === "head:todo")).toMatchObject({ count: 5 });
    expect(items.find((i) => i.key === "head:done")).toMatchObject({ count: 0 });
  });

  it("folds an epic by its uid, never its key, and J / K walk what is shown", () => {
    const folded = listOf(family(), { foldedEpics: new Set(["uid-epic"]) });
    expect(rowIn(folded, "task-6").fold).toMatchObject({ folded: true, label: EPIC_FOLD_WORDS.unfold });
    expect(stepRow(folded, "task-6", 1)).toBe("task-5");
    expect(stepRow(listOf(family()), "task-6", 1)).toBe("task-7");
    // A key is no uid: a fold kept by "task-6" folds nothing.
    expect(keys(listOf(family(), { foldedEpics: new Set(["task-6"]) }))).toContain("task-7");
  });

  it("keeps a task the query lets through under its epic, the epic shown over it whether or not it matches", () => {
    // `docs` labels task-1 — under the epic — task-4 and task-5; the epic itself, nothing.
    const { snapshot, board } = heldAt(3, 13);
    const items = listOf({ tasks: snapshot.tasks, board }, { query: { label: "docs" } });
    expect(keys(items).filter((k) => !k.startsWith("head:"))).toEqual(["task-4", "task-6", "task-1", "task-5"]);
    expect(items.find((i) => i.key === "head:todo")).toMatchObject({ count: 4 });
    // An epic that matches with none of its tasks: shown alone.
    const alone = listOf(editedAt(3, 13, { "task-6": { head: { labels: ["plan"] } } }), { query: { label: "plan" } });
    expect(keys(alone).filter((k) => !k.startsWith("head:"))).toEqual(["task-6"]);
  });
});
