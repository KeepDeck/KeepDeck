import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { subtasksOf } from "./linksView";
import { stepRow, type ListItem } from "./listView";
import { boardOf, task } from "./madeBoard.test-support";
import { hostIn, openRowOf, withOpenRow } from "./openRow";
import { NOT_NARROWED, type Narrowing } from "./queryView";
import type { ShownTeam } from "./teamOnScreen";
import { topOn, topViewOf, treeHostsOf, treeViewOf, type TreeFolds } from "./treeView";

it("keeps a child visible when its parent is on another team, without leaking the other team's children", () => {
  const parent = task(1);
  const middle = task(2, "todo", { epic: "task-1" }, { teamId: null });
  const child = task(3, "todo", { epic: "task-2" }, { labels: ["bug"] });
  const board = boardOf(parent, middle, child);
  const rows = (query: Narrowing) => treeViewOf([parent, child], board, API, 0, query, ALL_OPEN, null, null).flatMap((one) => one.kind === "row" ? [one.key] : []);
  expect(rows(NOT_NARROWED)).toEqual(["task-1", "task-3"]);
  expect(rows(labelled)).toEqual(["task-3"]);
});

const API: readonly ShownTeam[] = [{ id: "team-1", name: "api" }];
const NONE: ReadonlySet<string> = new Set();
const AS_OPENED: TreeFolds = { folded: NONE, opened: NONE };
/** Narrowed, everything starts open. */
const ALL_OPEN: TreeFolds = { folded: NONE, opened: null };
const labelled: Narrowing = { label: "bug", assignee: null, found: null };

/** Task `n`, under task `over`. */
const under = (over: number, n: number, status: TaskStatus = "todo", labels: string[] = []) => task(n, status, { epic: `task-${over}` }, { labels });
const root = (n: number, status: TaskStatus = "todo", labels: string[] = []) => task(n, status, {}, { labels });

interface Shown {
  folds?: TreeFolds;
  query?: Narrowing;
  /** The task it starts at, and the one that is open, by number. */
  top?: number;
  open?: number;
  shown?: readonly ShownTeam[];
}
function itemsOf(tasks: TaskView[], { folds = AS_OPENED, query = NOT_NARROWED, top, open, shown = API }: Shown = {}): ListItem[] {
  const board = boardOf(...tasks);
  const by = (n: number | undefined) => (n === undefined ? null : present(board.tasks[`uid-${n}`], `task ${n}`));
  const opened = by(open);
  const items = treeViewOf(tasks, board, shown, 0, query, folds, by(top), opened?.head.id ?? null);
  return opened ? withOpenRow(items, openRowOf(opened, board, shown, 0, query, true), treeHostsOf(opened, board)) : items;
}
/** The items in short: how deep, what leads the row, the task's number or the
 * line's words, and the mark. */
const said = (items: readonly ListItem[]) =>
  items.map((item) => {
    if (item.kind === "row") {
      const lead = item.branch?.lead ?? null;
      const sign = lead === null ? "" : lead.kind === "down" ? "→" : lead.open ? "v" : ">";
      return `${"  ".repeat(item.branch?.level ?? 9)}${sign}${item.key.replace("task-", "")}${item.mark === null ? "" : " open now"}`;
    }
    if (item.kind === "closed") return `${"  ".repeat(item.level)}${item.folded ? ">" : "v"}${item.label}`;
    return item.kind === "work" ? `${item.title} ${item.count?.text}` : item.label;
  });

/** Five levels: 1 over 2 over 3 over 4 over 5. */
const FIVE = [root(1), under(1, 2), under(2, 3), under(3, 4), under(4, 5)];

describe("the list by parent", () => {
  it("draws three levels of five, the third with an arrow down", () => {
    expect(said(itemsOf(FIVE))).toEqual(["v1", "  v2", "    →3"]);
  });

  it("starts at the task made its top, which leads nowhere itself and ignores its fold", () => {
    expect(said(itemsOf(FIVE, { top: 3 }))).toEqual(["3", "  v4", "    5"]);
    expect(said(itemsOf(FIVE, { top: 3, folds: { folded: new Set(["uid-3"]), opened: NONE } }))).toEqual(["3", "  v4", "    5"]);
  });

  it("has the parents first, then the open under nothing with their number, then every closed one in a line", () => {
    const tasks = [root(1), root(2), under(2, 3), root(4, "done"), root(5, "cancelled"), under(5, 6, "done"), root(7)];
    expect(said(itemsOf(tasks))).toEqual(["v2", "  3", "No parent 2", "1", "7", ">2 closed"]);
    // Opened, a closed parent has its own closed in a line one further in.
    expect(said(itemsOf(tasks, { folds: { folded: NONE, opened: new Set(["closed:"]) } })).slice(-4)).toEqual(["v2 closed", "4", "v5", "  >1 closed"]);
  });

  it("takes one whose parent the board does not hold for one under nothing", () => {
    expect(said(itemsOf([under(99, 1)]))).toEqual(["No parent 1", "1"]);
  });

  it("puts a parent's closed tasks after its open ones, in a line at their level, shut at first", () => {
    const tasks = [root(1), under(1, 2, "done"), under(1, 3), under(1, 4, "done"), under(3, 5, "done")];
    expect(said(itemsOf(tasks))).toEqual(["v1", "  v3", "    >1 closed", "  >2 closed"]);
    expect(said(itemsOf(tasks, { folds: { folded: NONE, opened: new Set(["closed:uid-1"]) } }))).toEqual(["v1", "  v3", "    >1 closed", "  v2 closed", "  2", "  4"]);
  });

  it("folds a branch to its parent's row", () => {
    expect(said(itemsOf(FIVE, { folds: { folded: new Set(["uid-1"]), opened: NONE } }))).toEqual([">1"]);
  });

  it("has a parent's tasks in the order the card has them", () => {
    const tasks = [root(1), under(1, 2, "backlog"), under(1, 3), under(1, 4, "in-progress"), under(1, 5, "blocked"), under(1, 6, "review"), under(1, 7)];
    const rows = itemsOf(tasks).flatMap((item) => (item.kind === "row" && item.key !== "task-1" ? [item.key] : []));
    expect(rows).toEqual(subtasksOf(boardOf(...tasks), "task-1").open.map((one) => one.head.id));
  });

  it("is in no group: nothing in it takes a drop", () => {
    expect(new Set(itemsOf([...FIVE, root(8), root(9, "done")]).map((item) => item.status))).toEqual(new Set([null]));
  });

  it("names a root's team in a list of several, and not what is under it", () => {
    const both = [...API, { id: "team-2", name: "web" }];
    const teams = itemsOf([...FIVE, root(8)], { shown: both }).flatMap((item) => (item.kind === "row" ? [item.line.team] : []));
    expect(teams).toEqual(["api", null, null, "api"]);
    // A tree that starts deeper has nothing over it to say it.
    const deeper = itemsOf(FIVE, { shown: both, top: 3 }).flatMap((item) => (item.kind === "row" ? [item.line.team] : []));
    expect(deeper).toEqual(["api", null, null]);
  });
});

describe("the list by parent, narrowed", () => {
  const narrowed = (tasks: TaskView[], over: Shown = {}) => said(itemsOf(tasks, { query: labelled, folds: ALL_OPEN, ...over }));

  it("draws what matches under every parent of it, with how many of how many", () => {
    const tasks = [root(1), under(1, 2), under(1, 3, "todo", ["bug"]), root(4, "todo", ["bug"]), root(5), under(1, 6, "done", ["bug"]), under(1, 7, "done")];
    expect(narrowed(tasks)).toEqual(["v1", "  3", "  v1 / 2 closed", "  6", "No parent 1 / 2", "4"]);
  });

  it("stands a match deeper than the third level right under its parent there, unmarked, and has no arrow", () => {
    const tasks = [root(1), under(1, 2), under(2, 3), under(3, 4), under(4, 5, "todo", ["bug"]), under(3, 6, "done", ["bug"])];
    expect(narrowed(tasks)).toEqual(["v1", "  v2", "    3", "    5", "    6"]);
  });

  it("leads a match with nothing found under it by no chevron, and folds what is shut in it", () => {
    expect(narrowed([root(1, "todo", ["bug"]), under(1, 2)])).toEqual(["1"]);
    const tasks = [root(1), under(1, 2, "done", ["bug"])];
    expect(narrowed(tasks, { folds: { folded: new Set(["closed:uid-1"]), opened: null } })).toEqual(["v1", "  >1 / 1 closed"]);
  });
});

describe("the open task's row in the tree", () => {
  const folded = (...uids: string[]): TreeFolds => ({ folded: new Set(uids), opened: NONE });

  it("has no word at its own place", () => {
    expect(said(itemsOf(FIVE, { open: 3 }))).toEqual(["v1", "  v2", "    →3"]);
  });

  it("stands right under its nearest parent drawn, one further in and never past the third level", () => {
    expect(said(itemsOf(FIVE, { open: 5 }))).toEqual(["v1", "  v2", "    →3", "    5 open now"]);
    expect(said(itemsOf(FIVE, { open: 3, folds: folded("uid-2") }))).toEqual(["v1", "  >2", "    3 open now"]);
    expect(said(itemsOf(FIVE, { open: 3, folds: folded("uid-1") }))).toEqual([">1", "  3 open now"]);
  });

  it("stands under the line that folds it, or folds what it is under", () => {
    const tasks = [root(1), under(1, 2), under(1, 3, "done"), under(3, 4, "done"), root(5, "done")];
    expect(said(itemsOf(tasks, { open: 3 }))).toEqual(["v1", "  2", "  >1 closed", "  3 open now", ">1 closed"]);
    expect(said(itemsOf(tasks, { open: 4 }))).toEqual(["v1", "  2", "  >1 closed", "  4 open now", ">1 closed"]);
    expect(said(itemsOf(tasks, { open: 5 })).slice(-2)).toEqual([">1 closed", "5 open now"]);
    // With its parent folded the line is not there.
    expect(said(itemsOf(tasks, { open: 3, folds: folded("uid-1") }))).toEqual([">1", "  3 open now", ">1 closed"]);
  });

  it("stands first with none of its parents drawn: another top, or a filter it does not pass", () => {
    expect(said(itemsOf(FIVE, { top: 3, open: 2 }))[0]).toBe("2 open now");
    const tasks = [root(1), root(2, "todo", ["bug"])];
    expect(said(itemsOf(tasks, { query: labelled, folds: ALL_OPEN, open: 1 }))).toEqual(["1 open now", "No parent 1 / 2", "2"]);
  });

  it("names its team unless the visible parent already says it", () => {
    const both = [...API, { id: "team-2", name: "web" }];
    const teamOf = (over: Shown) => itemsOf(FIVE, { open: 2, shown: both, ...over }).flatMap((item) => (item.kind === "row" && item.mark !== null ? [item.line.team] : []));
    expect(teamOf({ folds: folded("uid-1") })).toEqual([null]);
    expect(teamOf({ top: 3 })).toEqual(["api"]);
    const other = task(2, "todo", { epic: "task-1" }, { teamId: "team-2" });
    const items = itemsOf([root(1), other], { open: 2, shown: both, folds: folded("uid-1") });
    expect(items.find((item) => item.key === "task-2")).toMatchObject({ line: { team: "web" } });
  });

  it("is where the walk goes on from, over the lines of the closed", () => {
    const tasks = [root(1), under(1, 2), under(1, 3, "done"), root(4)];
    const items = itemsOf(tasks, { open: 3 });
    expect([stepRow(items, "task-3", -1), stepRow(items, "task-3", 1)]).toEqual(["task-2", "task-4"]);
    const shut = itemsOf(tasks);
    expect(stepRow(shut, "task-2", 1)).toBe("task-4");
  });

  it("leaves a task below a top to its nearest parent that all the tasks draw", () => {
    const board = boardOf(...FIVE);
    expect(hostIn(itemsOf(FIVE), treeHostsOf(present(board.tasks["uid-5"], "the fifth"), board))).toBe("task-3");
  });
});

describe("the top of the tree", () => {
  const board = boardOf(...FIVE);

  it("is the list's it was chosen in, while the board and the team have it", () => {
    const top = (list: string, uid = "uid-3") => ({ treeTop: { list, uid } });
    expect(topOn(top("team-1"), "team-1", board)?.head.id).toBe("task-3");
    expect(topOn(top("all"), "all", board)?.head.id).toBe("task-3");
    expect([topOn(top("team-1"), "team-2", board), topOn(top("team-1", "uid-99"), "team-1", board), topOn({ treeTop: null }, "team-1", board)]).toEqual([null, null, null]);
    // Handed to another team since.
    expect(topOn(top("team-2"), "team-2", board)).toBeNull();
  });

  it("leads up to its parent, by its title, or to all alone from one under nothing", () => {
    expect(topViewOf(FIVE[2], board)).toEqual({ up: { uid: "uid-2", title: "Title 2", label: "Up to Title 2" } });
    expect(topViewOf(FIVE[0], board)).toEqual({ up: null });
  });
});
