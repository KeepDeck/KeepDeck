import { describe, expect, it } from "vitest";
import type { Match } from "../../ipc/generated/tasks/Match";
import type { EpicProgress } from "../../ipc/generated/tasks/EpicProgress";
import type { StatusCounts } from "../../ipc/generated/tasks/StatusCounts";
import { epicMarkOf, statusMark, statusRing, taskRowViewOf } from "./taskRowView";
import { taskByKey, type HeldBoard } from "./boardView";
import { LAST_LIFE, heldAt } from "./published.test-support";
import { present } from "@keepdeck/plugin-api/testing";
import { NOT_NARROWED } from "./queryView";
import { holderOf } from "./words";

const NOW = 100_000;
/** A list narrowed to nothing, no work moved under its epics. */
const PLAIN = { query: NOT_NARROWED, lastMoves: new Map(), shown: [] };

describe("a row over what the board publishes", () => {
  it("says what it waits on while the board calls the blocker's status open", () => {
    // Life 1 at 9: task-2 waits on task-1, still to do.
    const { board } = heldAt(1, 9);
    const waiting = taskByKey(board, "task-2");
    if (!waiting) throw new Error("task-2 on the board");
    const row = taskRowViewOf(waiting, board, NOW, PLAIN);
    expect(row).toMatchObject({ id: "task-2", title: "Review the brief", holder: { mark: "–", name: "unassigned" }, epic: null });
    expect(row.blockerSigns.map((sign) => sign.text)).toEqual(["waits on task-1"]);
  });

  it("leaves out of a narrow row only what it says another way, and only of an epic with both blockers' signs", () => {
    // The last life's board: `held` waits on one task still open and one that is not.
    const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
    const tasks = Object.values(board.tasks);
    const idOf = (open: boolean) => present(tasks.find((task) => board.facts.open.includes(task.head.status) === open), `a task ${open ? "open" : "closed"}`).head.id;
    const rowOf = (kind: "epic" | "task", blockedBy: string[]) => {
      const { epicTasks } = present(taskByKey(heldAt(3, 4).board, "task-6"), "the epic").facts;
      const task = present(tasks[0], "a task");
      const row = taskRowViewOf({ head: { ...task.head, kind }, facts: { ...task.facts, blockedBy, epicTasks: kind === "epic" ? epicTasks : null } }, board, NOW, PLAIN);
      return [row.barClassName, ...row.blockerSigns.map((sign) => sign.wordsClassName)];
    };
    const [open, closed] = [idOf(true), idOf(false)];
    expect(rowOf("epic", [open, closed])).toEqual(["tasks__epic-bar tasks__row-spare", null, "tasks__row-spare"]);
    expect(rowOf("epic", [open])).toEqual(["tasks__epic-bar", null]);
    expect(rowOf("epic", [closed])).toEqual(["tasks__epic-bar", null]);
    expect(rowOf("task", [open, closed])).toEqual(["tasks__epic-bar", null, null]);
  });

  it("marks an epic by how its tasks stand, as the board counts them", () => {
    // Life 3: the epic task-6 holds task-1, to do at 4 and done at 10.
    const at = (version: number) => {
      const { board } = heldAt(3, version);
      const epic = taskByKey(board, "task-6");
      if (!epic) throw new Error("the epic on the board");
      return taskRowViewOf(epic, board, NOW, PLAIN).epic;
    };
    expect(at(4)).toMatchObject({ chip: "EPIC", count: "0/1", summary: "0 of 1 done", label: "0 of 1 tasks done — 1 to do" });
    expect(at(10)).toMatchObject({ count: "1/1", summary: "1 of 1 done", label: "1 of 1 tasks done" });
  });
});

describe("a row's own fields", () => {
  /** The row of `key` on `board`, two minutes after task-7 last moved. */
  const row = (board: HeldBoard, key: string) => taskRowViewOf(present(taskByKey(board, key), key), board, 1060 + 120_000, PLAIN);

  it("says the priority, the assignee or the pool, the age and the labels", () => {
    // Life 3 at 13: task-7, the one high task, last moved at 1060; task-4 labelled docs.
    const { board } = heldAt(3, 13);
    expect(row(board, "task-7")).toMatchObject({
      id: "task-7",
      priority: { className: "tasks__priority tasks__priority--high", label: "High priority" },
      className: "tasks__row",
      labels: [],
      moreLabels: null,
      holder: { mark: "–", name: "unassigned" },
      age: { text: "2m" },
      ring: { fill: 0, tone: "none", barred: false, label: "To do" },
    });
    expect(row(board, "task-4")).toMatchObject({ priority: null, labels: [{ name: "docs", className: "kd-tag tasks__row-label" }], moreLabels: null });
    // The last life: task-4 is held by impl-1, blocked.
    const { board: last } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
    expect(row(last, "task-4")).toMatchObject({ holder: { mark: null, name: "impl-1" }, ring: { tone: "failed", barred: true } });
    expect(row(last, "task-3")).toMatchObject({ className: "tasks__row tasks__row--closed tasks__row--cancelled" });
    expect(row(last, "task-8")).toMatchObject({ className: "tasks__row tasks__row--closed" });
  });

  it("folds every label but the first behind their count", () => {
    const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
    const task = present(taskByKey(board, "task-4"), "task-4");
    const more = (...labels: string[]) => taskRowViewOf({ ...task, head: { ...task.head, labels } }, board, NOW, PLAIN);
    expect(more("ui").moreLabels).toBeNull();
    expect(more("ui", "bug").moreLabels).toEqual({ text: "+1", label: "1 more label: bug", names: ["bug"] });
    const five = more("a", "b", "c", "d", "e");
    expect(five.moreLabels).toMatchObject({ text: "+4", names: ["b", "c", "d", "e"] });
    expect(five.labels.filter((label) => label.className.includes("tasks__row-label--more")).map((label) => label.name)).toEqual(["b", "c", "d", "e"]);
  });
});

describe("a row's blockers, folded into two signs at most", () => {
  // The last life: task-2 and task-9 to do, task-5 parked, task-8 done, task-3 cancelled.
  const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
  const titleOf = (id: string) => present(taskByKey(board, id), id).head.title;
  /** The signs of a task the board says is blocked by `blockedBy`. */
  const signs = (...blockedBy: string[]) => {
    const task = present(taskByKey(board, "task-4"), "task-4");
    return taskRowViewOf({ ...task, facts: { ...task.facts, blockedBy } }, board, NOW, PLAIN).blockerSigns;
  };

  it("none for a task that waits on nothing", () => {
    expect(signs()).toEqual([]);
  });

  it("a closed task is held by nothing: no blocker still open is said, one resolved is", () => {
    const closed = present(taskByKey(board, "task-3"), "task-3");
    const row = taskRowViewOf({ ...closed, facts: { ...closed.facts, blockedBy: ["task-2", "task-8"] } }, board, NOW, PLAIN);
    expect(row.blockerSigns.map((sign) => [sign.kind, sign.text])).toEqual([["resolved", "task-8"]]);
  });

  it("one open blocker: named, in the failed hue; a press shows what the task waits on", () => {
    expect(signs("task-2")).toEqual([
      {
        kind: "open",
        shows: { kind: "waits", closed: false },
        text: "waits on task-2",
        ring: null,
        className: "kd-tag kd-tag--outline tasks__tag--blocking",
        wordsClassName: null,
        head: "Waits on",
        rows: [{ id: "task-2", title: titleOf("task-2"), ring: statusRing("todo"), holder: holderOf(present(taskByKey(board, "task-2"), "task-2").head.assignee, board.facts.person) }],
        label: "Waits on: task-2 · to do",
      },
    ]);
  });

  it("many open: one sign, the first named, the rest counted — and every one in its box", () => {
    expect(signs("task-2", "task-5", "task-9")).toMatchObject([
      {
        text: "waits on task-2 +2",
        rows: ["task-2", "task-5", "task-9"].map((id) => ({ id, title: titleOf(id) })),
        label: "Waits on: task-2 · to do, task-5 · backlog, task-9 · to do",
      },
    ]);
  });

  it("only resolved: one struck chip, with the ring of the blocker it names", () => {
    expect(signs("task-8", "task-3")).toMatchObject([
      {
        kind: "resolved",
        shows: { kind: "waits", closed: true },
        text: "task-8 +1",
        ring: statusMark("done"),
        className: "kd-tag kd-tag--outline tasks__tag--resolved",
        wordsClassName: null,
        head: "Resolved — holds nothing",
        rows: [
          { id: "task-8", ring: statusRing("done") },
          { id: "task-3", ring: statusRing("cancelled") },
        ],
        label: "Resolved — holds nothing: task-8 · done, task-3 · cancelled",
      },
    ]);
    expect(signs("task-3")).toMatchObject([{ text: "task-3", ring: statusMark("cancelled") }]);
  });

  it("mixed: what holds it first, whatever the order they were linked in", () => {
    expect(signs("task-3", "task-2", "task-8").map((sign) => [sign.kind, sign.text])).toEqual([
      ["open", "waits on task-2"],
      ["resolved", "task-3 +1"],
    ]);
  });

  it("a blocker that is not on the board is neither named nor counted", () => {
    expect(signs("task-404", "task-2").map((sign) => sign.text)).toEqual(["waits on task-2"]);
    expect(signs("task-404")).toEqual([]);
  });
});

describe("epicMarkOf — what says a row is an epic", () => {
  /** The mark of an epic whose tasks stand as `over` counts them, its
   * progress as the board publishes it: done, open and cancelled. */
  const mark = (over: Partial<StatusCounts>, progress: EpicProgress) =>
    epicMarkOf({ counts: { backlog: 0, todo: 0, "in-progress": 0, blocked: 0, review: 0, done: 0, cancelled: 0, ...over }, progress });

  // What the board counts — done and open, cancelled apart — is its own
  // (`EpicProgress`); the mark neither paints nor names cancelled work.
  it("says done of the work the board counts as a count, a bar of what is done and words — cancelled work in neither", () => {
    expect(mark({ done: 2, review: 1, "in-progress": 1, todo: 1, cancelled: 4 }, { done: 2, open: 3, cancelled: 4 })).toEqual({
      chip: "EPIC",
      count: "2/5",
      parts: [
        { tone: "done", share: 40 },
      ],
      label: "2 of 5 tasks done — 1 review, 1 in progress, 1 to do",
      summary: "2 of 5 done",
      composition: "1 review, 1 in progress, 1 to do",
    });
  });

  it("names the rest from what is closest to done: the stuck after the work under way, before what is not begun", () => {
    const one = mark({ backlog: 1, todo: 1, "in-progress": 1, blocked: 1, review: 1, done: 1, cancelled: 1 }, { done: 1, open: 5, cancelled: 1 });
    expect(one.count).toBe("1/6");
    expect(one.parts).toEqual([{ tone: "done", share: 100 / 6 }]);
    expect(one.label).toBe("1 of 6 tasks done — 1 review, 1 in progress, 1 blocked, 1 to do, 1 backlog");
  });

  it("leaves what is not done as bare track, the share the count's own", () => {
    expect(mark({ done: 1, todo: 1 }, { done: 1, open: 1, cancelled: 0 })).toMatchObject({ parts: [{ tone: "done", share: 50 }], label: "1 of 2 tasks done — 1 to do" });
    expect(mark({ backlog: 1, todo: 1 }, { done: 0, open: 2, cancelled: 0 })).toMatchObject({ count: "0/2", parts: [], label: "0 of 2 tasks done — 1 to do, 1 backlog" });
    expect(mark({ todo: 1, "in-progress": 1 }, { done: 0, open: 2, cancelled: 0 })).toMatchObject({ parts: [], label: "0 of 2 tasks done — 1 in progress, 1 to do" });
    expect(mark({ done: 1, todo: 99 }, { done: 1, open: 99, cancelled: 0 }).parts).toEqual([{ tone: "done", share: 1 }]);
  });

  it("with nothing counted — no tasks, or only cancelled ones — paints nothing and says 0 of 0", () => {
    const zero = { chip: "EPIC", count: "0/0", parts: [], label: "0 of 0 tasks done", summary: "0 of 0 done", composition: null };
    expect(mark({}, { done: 0, open: 0, cancelled: 0 })).toEqual(zero);
    expect(mark({ cancelled: 3 }, { done: 0, open: 0, cancelled: 3 })).toEqual(zero);
    expect(mark({ done: 3, cancelled: 1 }, { done: 3, open: 0, cancelled: 1 })).toMatchObject({ parts: [{ tone: "done", share: 100 }], label: "3 of 3 tasks done", composition: null });
  });
});

describe("statusRing — a task's place on the ladder as a ring", () => {
  it("fills by the rung, in the status's hue; blocked is barred, cancelled a grey disc", () => {
    expect(statusRing("todo")).toEqual({ fill: 0, tone: "none", barred: false, dashed: false, label: "To do" });
    // Parked: not yet on the ladder — an empty ring, dashed.
    expect(statusRing("backlog")).toEqual({ fill: 0, tone: "none", barred: false, dashed: true, label: "Backlog" });
    expect(statusRing("in-progress")).toMatchObject({ fill: 50, tone: "working", barred: false });
    expect(statusRing("review")).toMatchObject({ fill: 75, tone: "waiting" });
    expect(statusRing("done")).toMatchObject({ fill: 100, tone: "done" });
    expect(statusRing("blocked")).toMatchObject({ fill: 0, tone: "failed", barred: true });
    expect(statusRing("cancelled")).toMatchObject({ fill: 100, tone: "none", barred: false });
  });

  describe("a row a search found", () => {
    const { board } = heldAt(3, 4);
    const task = present(taskByKey(board, "task-1"), "task-1");
    const { title } = task.head;
    const pieces = [{ text: title.slice(0, 5), hit: true }, { text: title.slice(5), hit: false }];
    const snippet = { from: { kind: "comment", n: 3 } as const, pieces: [{ text: "limits", hit: true }] };
    const found = (hit: Partial<Match>) => {
      const one: Match = { id: "task-1", number: false, title: [], snippet: null, ...hit };
      return taskRowViewOf(task, board, NOW, { query: { label: null, assignee: null, found: new Map([["task-1", one]]) }, lastMoves: new Map(), shown: [] }).found;
    };

    it("marks its title, and says where else it was found only when the title does not", () => {
      expect(found({ title: pieces, snippet })).toEqual({ title: pieces, text: null });
      expect(found({ snippet })).toEqual({ title: null, text: { place: "in comment 3", pieces: snippet.pieces } });
      expect(found({ number: true })).toEqual({ title: null, text: null });
      expect(taskRowViewOf(task, board, NOW, PLAIN).found).toBeNull();
    });

    it("shows a title renamed since the answer as it is now", () => {
      expect(found({ title: [{ text: "Another", hit: true }] })?.title).toBeNull();
    });
  });
});
