import { describe, expect, it } from "vitest";
import { headingAt } from "@keepdeck/ui-kit/listHeading";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { Match } from "../../ipc/generated/tasks/Match";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { HeldBoard } from "./boardView";
import { LAST_LIFE, heldAt, teamAt } from "./published.test-support";
import {
  LIST_HEAD_ESTIMATE_PX,
  LIST_ROW_ESTIMATE_PX,
  isListHeading,
  listHeadingClassName,
  listItemEstimate,
  listItemKey,
  listViewOf,
  dropEchoOf,
  epicFoldsAfterOn,
  headingNote,
  rowInFlightOf,
  groupDropClassName,
  listHeadingDropClassName,
  listRowClassName,
  rowStepOf,
  stepRow,
  type GroupEdge,
  type ListItem,
  type ListRow,
  type WalkKey,
} from "./listView";
import type { ShownTeam } from "./teamOnScreen";
import { NOT_NARROWED, type Narrowing } from "./queryView";
import { IDLE, rowGrip, type DragState } from "./rowDrag";
import type { TaskRowView } from "./taskRowView";
import { BOARD_ORDER, EPIC_FOLD_WORDS } from "./words";
import { present } from "@keepdeck/plugin-api/testing";

const NOW = 100_000;
const NOTHING = new Set<never>();
const API: readonly ShownTeam[] = [{ id: "team-1", name: "api" }];

/** The list of team-1's tasks, laid out as the dialog lays it out. */
function listOf(
  { tasks, board }: { tasks: readonly TaskView[]; board: HeldBoard },
  view: { query?: Narrowing; folded?: ReadonlySet<string>; openId?: string | null; foldedEpics?: ReadonlySet<string> } = {},
): ListItem[] {
  return listViewOf(tasks, board, API, NOW, view.query ?? NOT_NARROWED, view.folded ?? NOTHING, view.openId ?? null, view.foldedEpics ?? NOTHING);
}

/** Team-1 at the last life's end (`LAST_LIFE`). */
const last = () => teamAt(LAST_LIFE.life, LAST_LIFE.version);

const keys = (items: readonly ListItem[]) => items.map(listItemKey);
const rowIn = (items: readonly ListItem[], key: string): ListRow => {
  const item = items.find((i) => i.key === key);
  if (!item || item.kind !== "row") throw new Error(`expected row ${key}`);
  return item;
};
const edgeIn = (items: readonly ListItem[], key: string): GroupEdge => present(items.find((i) => i.key === key), `the ${key} item`).edge;

describe("the list over what the board publishes", () => {
  const rows = (items: readonly ListItem[]) => items.flatMap((item) => (item.kind === "row" ? [`${item.status}:${item.key}:${item.lead}`] : []));
  const heads = (items: readonly ListItem[]) => Object.fromEntries(items.flatMap((item) => (item.kind === "head" && !item.empty ? [[item.status, `${item.count} ${item.note ?? ""}`.trim()]] : [])));

  it("lays the team's tasks out in its queue, each epic with its tasks under it, closed ones too", () => {
    // Life 3: the epic task-6 holds task-1 — to do at 4, done at 10.
    for (const version of [4, 10]) {
      const { snapshot, board } = heldAt(3, version);
      const items = listOf({ tasks: snapshot.tasks, board });
      expect(rows(items), `at ${version}`).toEqual(["todo:task-4:none", "todo:task-6:fold", "todo:task-1:guide-end", "todo:task-5:none"]);
      // The closed task is Done's to count, and the note says where it stands.
      expect(heads(items)).toEqual(version === 4 ? { todo: "4" } : { todo: "3", done: "1 · 1 under task-6" });
    }
  });

  it("hides a folded epic's tasks and counts them all the same", () => {
    const { snapshot, board } = heldAt(3, 4);
    const items = listOf({ tasks: snapshot.tasks, board }, { foldedEpics: new Set(["uid-epic"]) });
    expect(rows(items)).toEqual(["todo:task-4:none", "todo:task-6:fold", "todo:task-5:none"]);
    expect(heads(items)).toEqual({ todo: "4" });
  });

  it("draws the task in flight as its row, an epic with its fold", () => {
    const { board } = heldAt(3, 4);
    const drag = { kind: "dragging" as const, id: "task-6", x: 0, y: 0, grip: { width: 1, offsetX: 0, offsetY: 0 }, from: "todo" as const, targets: new Set<never>() };
    expect(rowInFlightOf(drag, board, API, NOW, NOT_NARROWED, NOTHING)).toMatchObject({ lead: "fold", line: { id: "task-6" }, className: "tasks__row tasks__row--ghost" });
    expect(rowInFlightOf(drag, board, [{ id: "team-2", name: "web" }], NOW, NOT_NARROWED, NOTHING)).toBeNull();
    expect(rowInFlightOf({ kind: "idle" }, board, API, NOW, NOT_NARROWED, NOTHING)).toBeNull();
  });

  it("folds an epic as the latest fold, unfolds it, and keeps only the folds of epics still on the board", () => {
    // The last life holds two epics: uid-plan and uid-retire.
    const { board } = last();
    expect(epicFoldsAfterOn(["uid-retire"], "uid-plan", board)).toEqual(["uid-retire", "uid-plan"]);
    expect(epicFoldsAfterOn(["uid-plan", "uid-retire"], "uid-plan", board)).toEqual(["uid-retire"]);
    // An epic gone, and a task that is no epic, leave with the write.
    expect(epicFoldsAfterOn(["uid-gone", "uid-notes", "uid-retire"], "uid-plan", board)).toEqual(["uid-retire", "uid-plan"]);
  });
});

describe("the team's tasks as one list", () => {
  it("heads each status in the board's column order, each epic's family in its group", () => {
    const items = listOf(last());
    expect(keys(items)).toEqual([
      "head:blocked",
      "task-4",
      "head:backlog",
      "task-5",
      "head:todo",
      "task-1",
      "task-9",
      "task-2",
      "head:in-progress",
      "head:review",
      "head:done",
      "task-7",
      "task-8",
      "head:cancelled",
      "task-3",
    ]);
    // The seven groups, top to bottom, in the board order.
    expect(items.filter(isListHeading).map((h) => h.status)).toEqual([...BOARD_ORDER]);
  });

  it("heads every status even when the query leaves it empty, counting those that match, of all", () => {
    // `docs` labels task-2 alone, under the epic task-1.
    const items = listOf(last(), { query: { label: "docs", assignee: null, found: null } });
    expect(keys(items)).toEqual(["head:blocked", "head:backlog", "head:todo", "task-1", "task-2", "head:in-progress", "head:review", "head:done", "head:cancelled"]);
    // The epic is there for its task and is not counted.
    expect(items.find((i) => i.key === "head:todo")).toMatchObject({ kind: "head", label: "To do", count: "1 / 3", note: null, folded: false });
    const empty = items[0];
    if (empty?.kind !== "head") throw new Error("the list does not start with a heading");
    expect(empty).toMatchObject({ count: "0 / 1", note: null });
    expect(listHeadingClassName(empty)).toContain("tasks__group--empty");
  });

  it("folds a group to its heading alone — the heading stays, with the count of what it hides", () => {
    const items = listOf(last(), { folded: new Set(["done"]) });
    expect(keys(items)).not.toContain("task-7");
    expect(keys(items)).not.toContain("task-8");
    expect(items.find((i) => i.key === "head:done")).toMatchObject({ kind: "head", count: "2", folded: true });
  });

  it("marks the row of the open task, and only it", () => {
    const rows = listOf(last(), { openId: "task-5" }).filter((i): i is ListRow => i.kind === "row");
    expect(rows.filter((r) => r.open).map((r) => [r.key, r.className.includes("tasks__row--open")])).toEqual([["task-5", true]]);
    expect(rows.filter((r) => r.className.includes("tasks__row--open"))).toHaveLength(1);
  });

  it("guesses a heading's and a row's height apart", () => {
    const [head, row] = listOf(last());
    expect(listItemEstimate(head)).toBe(LIST_HEAD_ESTIMATE_PX);
    expect(listItemEstimate(row)).toBe(LIST_ROW_ESTIMATE_PX);
  });

  it("names the group any index is in — a heading heads itself; nothing before the first", () => {
    const items = listOf(last());
    const headingOf = (index: number) => headingAt(items, index, isListHeading)?.status;
    expect([0, 1, 2, 6, 8, 99].map(headingOf)).toEqual(["blocked", "blocked", "backlog", "todo", "in-progress", "cancelled"]);
    // A group starts at its heading, never at one of its rows.
    expect(isListHeading(items[0])).toBe(true);
    expect(isListHeading(items[1])).toBe(false);
    expect(isListHeading(items[2])).toBe(true);
  });

  it("dresses a heading in its status, folded or open", () => {
    expect(listHeadingClassName({ status: "review", folded: true, empty: false })).toBe("tasks__group tasks__group--review tasks__group--folded");
    expect(listHeadingClassName({ status: "todo", folded: false, empty: false })).toBe("tasks__group tasks__group--todo");
    expect(listHeadingClassName({ status: "todo", folded: false, empty: true })).toBe("tasks__group tasks__group--todo tasks__group--empty");
  });

  it("dresses a cancelled row as cancelled, and no other", () => {
    const cancelled = (items: readonly ListItem[]) => items.flatMap((i) => (i.kind === "row" && i.className.includes("tasks__row--cancelled") ? [i.key] : []));
    const { snapshot, board } = heldAt(1, 9);
    expect(cancelled(listOf({ tasks: snapshot.tasks, board }))).toEqual([]);
    expect(cancelled(listOf(last()))).toEqual(["task-3"]);
  });
});

describe("stepRow — J and K walk the tasks", () => {
  // The rows, top to bottom: task-4, task-5, task-1, task-9, task-2, task-7, task-8, task-3.
  const items = listOf(last());

  it("starts at the first row, moves over headings, and stops at the ends", () => {
    expect(stepRow(items, null, 1)).toBe("task-4");
    expect(stepRow(items, "task-4", 1)).toBe("task-5");
    expect(stepRow(items, "task-2", 1)).toBe("task-7");
    expect(stepRow(items, "task-4", -1)).toBe("task-4");
    expect(stepRow(items, "task-3", 1)).toBe("task-3");
    expect(stepRow([], null, 1)).toBeNull();
    // No open row in the list: J starts at the top, K at the bottom.
    expect(stepRow(items, null, -1)).toBe("task-3");
    expect(stepRow(items, "task-99", -1)).toBe("task-3");
  });

  it("goes on from the row with the keyboard when no open row is in the list, and from the open one when there is", () => {
    expect([stepRow(items, null, 1, "task-1"), stepRow(items, null, -1, "task-1")]).toEqual(["task-9", "task-5"]);
    expect(stepRow(items, "task-99", 1, "task-1")).toBe("task-9");
    expect(stepRow(items, "task-2", 1, "task-1")).toBe("task-7");
    expect(stepRow(items, null, 1, "task-99")).toBe("task-4");
  });

  const key = (code: string, over: Partial<Omit<WalkKey, "code">> = {}) =>
    rowStepOf({ code, metaKey: false, ctrlKey: false, altKey: false, inField: false, taken: false, inCard: false, ...over });

  it("reads the J key and the down arrow as down, K and the up arrow as up, anything else as no step", () => {
    expect([key("KeyJ"), key("ArrowDown")]).toEqual([1, 1]);
    expect([key("KeyK"), key("ArrowUp")]).toEqual([-1, -1]);
    expect(key("KeyL")).toBeNull();
    // A chord — with any of ⌘, Ctrl, Alt — is a shortcut's; a letter in a field is text.
    for (const code of ["KeyJ", "KeyK", "ArrowDown", "ArrowUp"]) {
      expect(key(code, { metaKey: true })).toBeNull();
      expect(key(code, { ctrlKey: true })).toBeNull();
      expect(key(code, { altKey: true })).toBeNull();
      expect(key(code, { inField: true })).toBeNull();
    }
  });

  it("leaves the arrows to whoever has them, and to the card they scroll; J and K walk from both", () => {
    for (const elsewhere of [{ taken: true }, { inCard: true }]) {
      expect([key("ArrowDown", elsewhere), key("ArrowUp", elsewhere)]).toEqual([null, null]);
      expect([key("KeyJ", elsewhere), key("KeyK", elsewhere)]).toEqual([1, -1]);
    }
  });
});

describe("the list in a drag", () => {
  const items = listOf(last());
  const dragging: DragState = { kind: "dragging", id: "task-5", x: 0, y: 0, grip: { width: 1, offsetX: 0, offsetY: 0 }, from: "backlog", targets: new Set(["in-progress", "done"]) };

  it("knows each row's group — where a drop on it lands: an epic's task, its epic's", () => {
    expect(rowIn(items, "task-4").status).toBe("blocked");
    expect(rowIn(items, "task-3").status).toBe("cancelled");
    expect(rowIn(items, "task-8").status).toBe("done");
    expect(rowIn(items, "task-9").status).toBe("todo");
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
    // Its own is no refusal.
    expect(groupDropClassName(at("backlog"), dragging, "backlog")).toBeNull();
    expect(groupDropClassName(at("done"), IDLE, null)).toBeNull();
  });

  it("frames the group under the pointer whole: its heading opens the frame, its last row closes it", () => {
    expect(["head:todo", "task-1", "task-9", "task-2"].map((key) => edgeIn(items, key))).toEqual(["top", "middle", "middle", "bottom"]);
    // One row: it alone closes the frame.
    expect([edgeIn(items, "head:blocked"), edgeIn(items, "task-4")]).toEqual(["top", "bottom"]);
    // No rows shown — empty, or folded: the heading is the whole frame.
    expect(edgeIn(items, "head:in-progress")).toBe("whole");
    expect(edgeIn(listOf(last(), { folded: new Set(["todo"]) }), "head:todo")).toBe("whole");
  });

  it("frames what the query leaves shown: its last shown row closes the frame, none shown is the heading alone", () => {
    // `docs`: of the epic task-1's tasks, task-2 shows and task-9 does not.
    const labelled = listOf(last(), { query: { label: "docs", assignee: null, found: null } });
    expect(["task-1", "task-2"].map((key) => edgeIn(labelled, key))).toEqual(["middle", "bottom"]);
    expect(edgeIn(labelled, "head:todo")).toBe("top");
    // Done has tasks, but none the query shows: its heading alone.
    expect(edgeIn(labelled, "head:done")).toBe("whole");
  });

  it("dims the row in flight and wears its group's part on every row and heading", () => {
    expect(listRowClassName(rowIn(items, "task-5"), dragging, null)).toContain("tasks__row--dragging");
    expect(listRowClassName(rowIn(items, "task-7"), dragging, "done")).toContain("tasks__drop--over");
    expect(listRowClassName(rowIn(items, "task-7"), IDLE, null)).toBe(rowIn(items, "task-7").className);
    const done = items.find((i) => i.key === "head:done");
    if (!done || done.kind !== "head") throw new Error("expected the done heading");
    expect(listHeadingDropClassName(done, dragging, null)).toBe("tasks__group tasks__group--done");
    expect(listHeadingDropClassName(done, dragging, "done")).toBe("tasks__group tasks__group--done tasks__drop--over tasks__drop-edge--top");
  });

  it("holds the row whole, where it was pressed", () => {
    expect(rowGrip({ left: 100, top: 50, width: 900 }, 700, 60)).toEqual({ width: 900, offsetX: 600, offsetY: 10 });
  });
});

describe("what a heading says of its group", () => {
  /** Team-1 at the last life's end with some tasks moved by hand, the counts
   * moved with them as the board does. */
  function moved(to: Record<string, TaskStatus>) {
    const { tasks, board } = last();
    const now = tasks.map((task) => ({ ...task, head: { ...task.head, status: to[task.head.id] ?? task.head.status } }));
    const counts = { backlog: 0, todo: 0, "in-progress": 0, blocked: 0, review: 0, done: 0, cancelled: 0 };
    for (const { head } of now) counts[head.status] += 1;
    const team = present(board.teams["team-1"], "team-1's facts");
    return {
      tasks: now,
      counts,
      board: { ...board, tasks: { ...board.tasks, ...Object.fromEntries(now.map((task) => [task.head.uid, task])) }, teams: { ...board.teams, "team-1": { ...team, counts } } },
    };
  }
  const headOf = (items: readonly ListItem[], status: TaskStatus) => present(items.filter(isListHeading).find((head) => head.status === status), `the ${status} heading`);

  it("counts the tasks of the status, though all of them stand under an epic elsewhere", () => {
    // The epic task-1 in progress, both its tasks in review.
    const on = moved({ "task-1": "in-progress", "task-2": "review", "task-9": "review" });
    for (const view of [{}, { foldedEpics: new Set(["uid-plan"]) }, { folded: new Set(["review"]) }]) {
      const review = headOf(listOf(on, view), "review");
      expect(review).toMatchObject({ count: "2", empty: false, edge: "whole" });
      expect(review.note).toContain("· 2 under task-1");
      expect(listHeadingClassName(review)).not.toContain("tasks__group--empty");
    }
  });

  it("gives every status the board's own number, whatever is folded", () => {
    const on = moved({ "task-1": "in-progress", "task-2": "review", "task-8": "blocked" });
    for (const view of [{}, { folded: new Set<string>(BOARD_ORDER), foldedEpics: new Set(["uid-plan", "uid-retire"]) }]) {
      expect(listOf(on, view).filter(isListHeading).map((head) => [head.status, head.count])).toEqual(BOARD_ORDER.map((status) => [status, `${on.counts[status]}`]));
    }
  });

  describe("narrowed to what a search found", () => {
    // Life 3 at 4: task-1 is under the epic task-6; task-4 and task-5 under none.
    const at = teamAt(3, 4);
    const foundOf = (...hits: (Partial<Match> & { id: string })[]): Narrowing => ({
      ...NOT_NARROWED,
      found: new Map(hits.map((hit) => [hit.id, { number: false, title: [], snippet: null, ...hit }])),
    });
    const ids = (items: readonly ListItem[]) => items.flatMap((item) => (item.kind === "row" ? [item.key] : []));

    it("keeps the list's order whatever the search's, and an epic over a task found under it", () => {
      const all = ids(listOf(at));
      const shown = ids(listOf(at, { query: foundOf({ id: "task-5" }, { id: "task-1" }, { id: "task-4" }) }));
      expect(shown).toEqual(all.filter((id) => ["task-1", "task-4", "task-5", "task-6"].includes(id)));
      expect(ids(listOf(at, { query: foundOf({ id: "task-1" }) }))).toEqual(["task-6", "task-1"]);
      // What was found on another team's board is no row here.
      expect(ids(listOf(at, { query: foundOf({ id: "task-999" }) }))).toEqual([]);
    });

    it("takes the label and the text together", () => {
      const labelled = { ...at, tasks: at.tasks.map((task) => (task.head.id === "task-4" ? { ...task, head: { ...task.head, labels: ["ui"] } } : task)) };
      expect(ids(listOf(labelled, { query: { ...foundOf({ id: "task-4" }, { id: "task-5" }), label: "ui" } }))).toEqual(["task-4"]);
    });

    it("counts what was found of all, and shuts what is shut in it", () => {
      const query = foundOf({ id: "task-1" });
      const status = present(at.tasks.find((task) => task.head.id === "task-1"), "task-1").head.status;
      expect(listOf(at, { query }).find((item) => item.key === `head:${status}`)).toMatchObject({ count: `1 / ${at.board.teams["team-1"]?.counts[status]}` });
      expect(ids(listOf(at, { query, foldedEpics: new Set([present(at.tasks.find((task) => task.head.id === "task-6"), "the epic").head.uid]) }))).toEqual(["task-6"]);
    });
  });

  it("puts the label the list is narrowed to first on its row, and on the row in flight", () => {
    const query = { label: "fr", assignee: null, found: null };
    const names = (line: TaskRowView | undefined) => line?.labels.map((label) => label.name);
    const others = ["fr", "de", "es", "i18n", "it"];
    const { tasks, board } = last();
    const wide = tasks.map((task) => (task.head.id === "task-4" ? { ...task, head: { ...task.head, labels: ["de", "es", "fr", "i18n", "it"] } } : task));
    const held = { ...board, tasks: { ...board.tasks, ...Object.fromEntries(wide.map((task) => [task.head.uid, task])) } };
    expect(names(rowIn(listOf({ tasks: wide, board: held }, { query }), "task-4").line)).toEqual(others);
    const drag = { kind: "dragging" as const, id: "task-4", x: 0, y: 0, grip: { width: 1, offsetX: 0, offsetY: 0 }, from: "todo" as const, targets: new Set<never>() };
    expect(names(rowInFlightOf(drag, held, API, NOW, query, NOTHING)?.line)).toEqual(others);
  });

  it("counts the epics when the tasks stand under more than one", () => {
    const on = moved({ "task-1": "in-progress", "task-2": "review", "task-8": "review" });
    expect(headOf(listOf(on), "review").note).toBe("· 2 under 2 epics");
  });

  it("says what waits on a blocker while the group is folded, first, and of open work alone", () => {
    const blocked = { folded: new Set(["blocked"]) };
    // task-4 waits on task-2, still open; its own row says so while it shows.
    expect(headOf(listOf(last()), "blocked").note).toBeNull();
    expect(headOf(listOf(last(), blocked), "blocked").note).toBe("· 1 waits on a blocker");
    // Nothing holds task-5.
    expect(headOf(listOf(last(), { folded: new Set(["backlog"]) }), "backlog").note).toBeNull();
    // Closed, it waits on nothing any more.
    expect(headOf(listOf(moved({ "task-4": "cancelled" }), { folded: new Set(["cancelled"]) }), "cancelled").note).toBeNull();
    // Beside a task under an epic elsewhere.
    expect(headOf(listOf(moved({ "task-2": "blocked" }), blocked), "blocked").note).toBe("· 1 waits on a blocker · 1 under task-1");
  });

  describe("after a drop on it", () => {
    /** What is said once `id` was dropped on `to`, its board drawn by `view`. */
    const echoOf = (id: string, to: TaskStatus, view: Parameters<typeof listOf>[1] = {}, on = moved({ [id]: to })) =>
      dropEchoOf({ id, to, rev: on.board.rev }, on.board, API, listOf(on, view));

    it("says a task is here while the group is folded, and nothing when its row is seen there", () => {
      const folded = { folded: new Set(["review"]) };
      expect(echoOf("task-5", "review", folded)).toEqual({ status: "review", words: "task-5 is here" });
      expect(echoOf("task-5", "review")).toBeNull();
      // Another group's fold is not this drop's.
      expect(echoOf("task-5", "review", { folded: new Set(["done"]) })).toBeNull();
    });

    it("names the epic a task stands under in another group, folded or not, and not one in the same group", () => {
      const under = { status: "review", words: "task-2 is under task-1" };
      expect(echoOf("task-2", "review")).toEqual(under);
      expect(echoOf("task-2", "review", { folded: new Set(["review"]) })).toEqual(under);
      expect(echoOf("task-2", "review", {}, moved({ "task-1": "review", "task-2": "review" }))).toBeNull();
    });

    it("says a task made in an epic is here though its row is seen, and under its epic in another group", () => {
      const said = (id: string, to: TaskStatus, on = moved({ [id]: to })) => dropEchoOf({ id, to, rev: on.board.rev, always: true }, on.board, API, listOf(on));
      expect(said("task-2", "review", moved({ "task-1": "review", "task-2": "review" }))).toEqual({ status: "review", words: "task-2 is here" });
      expect(said("task-2", "review")).toEqual({ status: "review", words: "task-2 is under task-1" });
    });

    it("waits for the board the answer names, and says nothing of a task that moved on or left the team", () => {
      const folded = { folded: new Set(["review"]) };
      const on = moved({ "task-5": "review" });
      const rev = on.board.rev;
      expect(dropEchoOf({ id: "task-5", to: "review", rev: rev + 1 }, on.board, API, listOf(on, folded))).toBe("later");
      expect(echoOf("task-5", "review", folded, moved({ "task-5": "done" }))).toBeNull();
      expect(dropEchoOf({ id: "task-5", to: "review", rev }, on.board, [{ id: "team-2", name: "web" }], listOf(on, folded))).toBeNull();
    });

    it("stands in the place of that group's note alone", () => {
      const echo = { status: "review" as const, words: "task-5 is here" };
      expect(headingNote({ status: "review", note: "· 2 under task-1" }, echo)).toBe("· task-5 is here");
      expect(headingNote({ status: "done", note: "· 2 under task-1" }, echo)).toBe("· 2 under task-1");
      expect(headingNote({ status: "review", note: null }, null)).toBeNull();
    });
  });

  it("is not muted while an epic stands in it for a task that matches, and is with nothing at all", () => {
    // `docs` labels task-2 alone: moved to review, it leaves To do its epic.
    const items = listOf(moved({ "task-2": "review" }), { query: { label: "docs", assignee: null, found: null } });
    expect(headOf(items, "todo")).toMatchObject({ count: "0 / 2", empty: false, edge: "top" });
    expect(headOf(items, "blocked")).toMatchObject({ count: "0 / 1", empty: true, edge: "whole" });
  });
});

describe("an epic with its tasks under it (B1)", () => {
  it("stands the epic in its own group, every task under it one step in, by group then queue order — and none in its own group", () => {
    // The epic task-1 holds task-2 and the urgent task-9, made after it but
    // first in the queue; the epic task-7, done, holds task-8.
    const items = listOf(last());
    expect(["task-1", "task-9", "task-2", "task-7", "task-8", "task-4"].map((k) => rowIn(items, k).lead)).toEqual(["fold", "guide", "guide-end", "fold", "guide-end", "none"]);
    expect(["task-1", "task-9", "task-2"].map((k) => rowIn(items, k).leadClassName)).toEqual([
      "tasks__row-lead",
      "tasks__row-lead tasks__row-lead--guide",
      "tasks__row-lead tasks__row-lead--guide tasks__row-lead--end",
    ]);
    expect(rowIn(items, "task-9").className).toContain("tasks__row--under-epic");
    expect(rowIn(items, "task-8").className).toContain("tasks__row--under-epic");
    expect(rowIn(items, "task-1").className).not.toContain("tasks__row--under-epic");
    // Its fold is kept by its uid: a task's id is per workspace, the folds are the app's.
    expect(rowIn(items, "task-1").fold).toEqual({ folded: false, label: EPIC_FOLD_WORDS.fold, uid: "uid-plan" });
    expect(rowIn(items, "task-9").fold).toBeNull();
    // Each task stands in its own status's group here: nothing to note.
    expect(items.find((i) => i.key === "head:todo")).toMatchObject({ count: "3", note: null });
    expect(items.find((i) => i.key === "head:done")).toMatchObject({ count: "2", note: null });
  });

  it("folds an epic by its uid, never its key, and J / K walk what is shown", () => {
    const folded = listOf(last(), { foldedEpics: new Set(["uid-plan"]) });
    expect(rowIn(folded, "task-1").fold).toMatchObject({ folded: true, label: EPIC_FOLD_WORDS.unfold });
    expect(folded.find((i) => i.key === "head:todo")).toMatchObject({ count: "3" });
    expect(stepRow(folded, "task-1", 1)).toBe("task-7");
    expect(stepRow(listOf(last()), "task-1", 1)).toBe("task-9");
    // A key is no uid: a fold kept by "task-1" folds nothing.
    expect(keys(listOf(last(), { foldedEpics: new Set(["task-1"]) }))).toContain("task-9");
  });

  it("keeps a task the query lets through under its epic, the epic shown over it whether or not it matches", () => {
    // Life 3 at 13: `docs` labels task-1 — under the epic task-6 — task-4 and task-5; the epic itself, nothing.
    const { snapshot, board } = heldAt(3, 13);
    const items = listOf({ tasks: snapshot.tasks, board }, { query: { label: "docs", assignee: null, found: null } });
    expect(keys(items).filter((k) => !k.startsWith("head:"))).toEqual(["task-4", "task-6", "task-1", "task-5"]);
    // Two of To do's four: the epic is there for its task, which is Done's.
    expect(items.find((i) => i.key === "head:todo")).toMatchObject({ count: "2 / 4" });
    expect(items.find((i) => i.key === "head:done")).toMatchObject({ count: "1 / 1", empty: false, edge: "whole" });
    // An epic that matches with none of its tasks: shown alone.
    const alone = listOf(last(), { query: { label: "site", assignee: null, found: null } });
    expect(keys(alone).filter((k) => !k.startsWith("head:"))).toEqual(["task-7"]);
  });
});

describe("the list of all teams", () => {
  // Two teams of one name: a deck may have them.
  const BOTH = [...API, { id: "team-2", name: "api" }];
  const { snapshot, board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
  const listed = (shown: readonly ShownTeam[], over: Partial<HeldBoard> = {}) => {
    const on = { ...board, ...over };
    return listViewOf(snapshot.tasks.filter((task) => shown.some((team) => team.id === task.head.teamId)), on, shown, NOW, NOT_NARROWED, NOTHING, null, NOTHING);
  };
  const rowsOf = (items: readonly ListItem[]) => items.flatMap((item) => (item.kind === "row" ? [item] : []));

  it("is one by status, in the board's queue, whose each heading counts the tasks of them all", () => {
    const backlog = snapshot.tasks.filter((task) => task.head.status === "todo" || task.head.status === "backlog").map((task) => task.head.id);
    expect(backlog).toContain("task-6");
    const items = listed(BOTH);
    for (const item of items) {
      if (item.kind === "head") expect(item.count, item.status).toBe(`${snapshot.tasks.filter((task) => task.head.status === item.status).length}`);
    }
    // The queue alone says which of two teams' tasks of one status is first.
    const { status } = present(snapshot.tasks.find((task) => task.head.id === "task-6"), "task-6").head;
    const tasks = Object.fromEntries(Object.entries(board.tasks).map(([uid, task]) => [uid, task.head.id === "task-5" ? { ...task, head: { ...task.head, status } } : task]));
    const order = (queue: string[]) =>
      rowsOf(listViewOf(Object.values(tasks), { ...board, tasks, queue }, BOTH, NOW, NOT_NARROWED, NOTHING, null, NOTHING))
        .filter((row) => row.status === status && ["task-5", "task-6"].includes(row.key))
        .map((row) => row.key);
    expect(order(["task-5", "task-6"])).toEqual(["task-5", "task-6"]);
    expect(order(["task-6", "task-5"])).toEqual(["task-6", "task-5"]);
  });

  it("names each row's team, and by its own id where two have one name — but not under an epic, whose row says it", () => {
    const rows = rowsOf(listed(BOTH));
    expect(rowIn(rows, "task-6").line).toMatchObject({ team: "api", teamId: "team-2" });
    expect(rowIn(rows, "task-1").line).toMatchObject({ team: "api", teamId: "team-1" });
    const under = rows.filter((row) => row.lead === "guide" || row.lead === "guide-end");
    expect(under.length).toBeGreaterThan(0);
    expect(under.map((row) => row.line.team)).toEqual(under.map(() => null));
    // A team's own list says it nowhere.
    expect(new Set(rowsOf(listed(API)).map((row) => row.line.team))).toEqual(new Set([null]));
  });

  it("has a team's tasks in the order that team's own list has them", () => {
    const own = rowsOf(listed(API)).map((row) => row.key);
    expect(rowsOf(listed(BOTH)).map((row) => row.key).filter((key) => own.includes(key))).toEqual(own);
  });

  it("takes in flight a task of any of them", () => {
    const drag: DragState = { kind: "dragging", id: "task-6", x: 0, y: 0, grip: rowGrip({ left: 0, top: 0, width: 10 }, 0, 0), from: "todo", targets: new Set() };
    expect(rowInFlightOf(drag, board, BOTH, NOW, NOT_NARROWED, NOTHING)?.line.team).toBe("api");
    expect(rowInFlightOf(drag, board, API, NOW, NOT_NARROWED, NOTHING)).toBeNull();
  });
});
