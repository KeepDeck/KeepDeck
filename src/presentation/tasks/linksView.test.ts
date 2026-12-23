import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Links } from "../../ipc/generated/tasks/Links";
import type { Mention } from "../../ipc/generated/tasks/Mention";
import type { TaskFacts } from "../../ipc/generated/tasks/TaskFacts";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { NOTHING_CHOSEN, linksViewOf, showing, subtasksOf, type LinksChoice, type LinksView, type MentionsRead } from "./linksView";
import { as, boardOf, epic, task } from "./madeBoard.test-support";
import { LAST_LIFE, heldAt } from "./published.test-support";
import { PERSON, notReadWords } from "./refusalWords";

const published = heldAt(LAST_LIFE.life, LAST_LIFE.version);
const range = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => from + i);
const key = (n: number) => `task-${n}`;
const LINKS: Links = { canAddDependant: false, chainStarts: [] };

/** Task-1 waiting on `blockers`, as its facts say it. */
const waiting = (blockers: TaskView[], facts: Partial<TaskFacts> = {}, status: TaskStatus = "todo") => {
  const open = blockers.filter((one) => published.board.facts.open.includes(one.head.status));
  return task(1, status, { blockedBy: blockers.map((one) => one.head.id), openBlockers: open.map((one) => one.head.id), ...facts });
};
const viewOn = (one: TaskView, others: TaskView[], choice: LinksChoice = NOTHING_CHOSEN, links: Links | null = LINKS, mentions: MentionsRead | null = null) => linksViewOf(one, links, mentions, boardOf(one, ...others), choice);

const tabs = (view: LinksView) => (view.line?.tabs ?? []).map((tab) => `${tab.label} ${tab.count}${tab.open ? "*" : ""}`);
/** The rows in short: a task by its key, a line by its words. */
const said = (view: LinksView) =>
  view.rows.map((row) => {
    switch (row.kind) {
      case "progress":
        return row.progress.summary;
      case "task":
        return row.id;
      case "fold":
      case "failed":
        return row.words;
      case "chain":
        return `${row.words} ${row.tasks.map(({ id }) => id).join(", ")}`;
    }
  });
/** What a press on the tab `label` leaves chosen. */
const pressed = (view: LinksView, label: string) => present(view.line?.tabs.find((tab) => tab.label === label), label).press;
/** What a press on the line that says `words` leaves chosen. */
const unfolded = (view: LinksView, words: string) => {
  const row = view.rows.find((one) => one.kind === "fold" && one.words === words);
  return row?.kind === "fold" ? row.press : NOTHING_CHOSEN;
};

describe("the kinds of links", () => {
  const under = [task(2, "todo", { epic: "task-1" }), task(3, "done", { epic: "task-1" })];
  const parent = (blockers: TaskView[]) => ({ ...as(epic, 1, "todo"), facts: { ...as(epic, 1, "todo").facts, blockedBy: blockers.map((one) => one.head.id), openBlockers: blockers.filter((one) => one.head.status !== "done").map((one) => one.head.id), unblocks: ["task-9"] } });

  it("names each that has a task, and opens what holds the task by itself, else its subtasks", () => {
    const holds = viewOn(parent([task(8)]), [...under, task(8), task(9)]);
    expect(tabs(holds).map((tab) => tab.replace(/\d+\/\d+/, "n"))).toEqual(["Subtasks n", "Waits on 1*", "Unblocks 1"]);
    expect(holds.line?.tabs.map((tab) => tab.className.includes("--holds"))).toEqual([false, true, false]);
    const resolved = viewOn(parent([task(8, "done")]), [...under, task(8, "done"), task(9)]);
    expect(resolved.line?.tabs.map(({ kind, open }) => [kind, open])).toEqual([["subtasks", true], ["waits", false], ["unblocks", false]]);
    expect(resolved.line?.tabs[1]).toMatchObject({ count: "0 of 1", className: "tasks__link-tab" });
    // What only waits on it is not opened unasked.
    expect(tabs(viewOn(task(1, "todo", { unblocks: ["task-9"] }), [task(9)]))).toEqual(["Unblocks 1"]);
  });

  it("opens the one pressed, folds it on a second press, and falls back when its last link goes", () => {
    const one = parent([task(8)]);
    const others = [...under, task(8), task(9)];
    const first = viewOn(one, others, pressed(viewOn(one, others), "Unblocks"));
    expect(said(first)).toEqual(["task-9"]);
    const shut = viewOn(one, others, pressed(first, "Unblocks"));
    expect([shut.rows, shut.line?.tabs.some((tab) => tab.open)]).toEqual([[], false]);
    // The one open by itself is folded too, and stays so.
    expect(viewOn(one, others, pressed(viewOn(one, others), "Waits on")).rows).toEqual([]);
    const lone = task(1, "todo", { blockedBy: ["task-8"], openBlockers: ["task-8"] });
    expect(tabs(viewOn(lone, [task(8)], { ...NOTHING_CHOSEN, tab: "unblocks" }))).toEqual(["Waits on 1*"]);
  });

  it("a closed task is held by nothing", () => {
    const view = viewOn(waiting([task(2)], {}, "done"), [task(2)]);
    expect([tabs(view), view.rows]).toEqual([["Waits on 0 of 1"], []]);
  });

  it("says that it waits with its parent and what that one waits on, each task apart, though it has no blocker of its own", () => {
    const held = (blockers: string[]) => viewOn(task(1, "todo", { waitingParent: { id: "task-9", blockers } }), []).line.held;
    expect(held(["task-2", "task-3"])).toEqual([{ text: "Waits with " }, { task: "task-9" }, { text: ", which waits on " }, { task: "task-2" }, { text: ", " }, { task: "task-3" }]);
    expect(held([])).toEqual([{ text: "Waits with " }, { task: "task-9" }, { text: ", which is Blocked" }]);
  });

  it("has its + with nothing linked and nothing to say, on a closed task too", () => {
    for (const status of ["in-progress", "done"] as const) {
      expect(viewOn(task(1, status), [], NOTHING_CHOSEN, null).line).toEqual({ closable: null, held: null, tabs: [], ready: null, add: { label: "Add a link", opens: { kind: "link", as: "subtask" } } });
    }
    // It can start, by the board's word.
    expect(viewOn(task(1, "todo", { issuable: true }), []).line).toMatchObject({ ready: "Can start now", tabs: [] });
  });
});

describe("the open list", () => {
  it("shows eight open ones whole; of nine, the first six and how many more, until asked for all", () => {
    const blockers = (n: number) => range(2, n + 1).map((at) => task(at));
    const list = (n: number, choice?: LinksChoice) => viewOn(waiting(blockers(n)), blockers(n), choice);
    expect(said(list(8))).toEqual(range(2, 9).map(key));
    expect(said(list(9))).toEqual([...range(2, 7).map(key), "3 more open"]);
    expect(said(list(9, unfolded(list(9), "3 more open")))).toEqual(range(2, 10).map(key));
  });

  it("puts the open ones first and folds the closed into one line, which opens and folds them", () => {
    // The only open one is the last of three.
    const blockers = [task(2, "done"), task(3, "cancelled"), task(4)];
    const list = (choice?: LinksChoice) => viewOn(waiting(blockers), blockers, choice);
    expect(said(list())).toEqual(["task-4", "2 closed"]);
    const open = list(unfolded(list(), "2 closed"));
    expect(said(open)).toEqual(["task-4", "2 closed", "task-2", "task-3"]);
    expect(said(list(unfolded(open, "2 closed")))).toEqual(["task-4", "2 closed"]);
    // Unfolded in one list, another's closed stay folded.
    const both = task(1, "todo", { blockedBy: ["task-2", "task-4"], openBlockers: ["task-4"], unblocks: ["task-3"] });
    const chosen = unfolded(viewOn(both, blockers), "1 closed");
    expect(said(viewOn(both, blockers, { ...chosen, tab: "unblocks" }))).toEqual(["1 closed"]);
  });

  it("keeps the list being read once something in it was unfolded, though the task comes to wait on another", () => {
    const subtasks = [...range(2, 10).map((n) => task(n, "todo", { epic: "task-1" })), task(11, "done", { epic: "task-1" })];
    const of = (blockers: TaskView[], choice?: LinksChoice) => {
      const one = as(epic, 1, "in-progress", { blockedBy: blockers.map((each) => each.head.id), openBlockers: blockers.map((each) => each.head.id) });
      return viewOn(one, [...subtasks, ...blockers], choice).line?.tabs.find((tab) => tab.open)?.kind;
    };
    const unread = viewOn(as(epic, 1, "in-progress"), subtasks);
    expect(of([task(12)])).toBe("waits");
    for (const words of ["3 more open", "1 closed"]) expect(of([task(12)], unfolded(unread, words))).toBe("subtasks");
  });

  it("is left as it stands: the list open by itself is still open when what opened it is done", () => {
    const one = (blocker: TaskView) => ({ ...waiting([blocker]), facts: { ...waiting([blocker]).facts, unblocks: ["task-9"] } });
    const left = viewOn(one(task(2)), [task(2), task(9)]).asShown;
    const back = viewOn(one(task(2, "done")), [task(2, "done"), task(9)], left);
    expect(back.line?.tabs.find((tab) => tab.open)?.kind).toBe("waits");
    expect(viewOn(one(task(2, "done")), [task(2, "done"), task(9)]).rows).toEqual([]);
  });

  it("marks the task just linked, till the next press, and not one left and come back to", () => {
    const blockers = [task(2), task(3)];
    const view = viewOn(waiting(blockers), [...blockers, task(9)], showing(NOTHING_CHOSEN, "waits", "task-3"));
    const fresh = (one: LinksView) => one.rows.flatMap((row) => (row.kind === "task" && row.className.includes("--fresh") ? [row.id] : []));
    expect(fresh(view)).toEqual(["task-3"]);
    for (const then of [pressed(view, "Waits on"), view.asShown]) expect(fresh(viewOn(waiting(blockers), blockers, { ...then, tab: "waits" }))).toEqual([]);
  });

  it("strikes a resolved blocker, and nothing else that is closed", () => {
    const done = task(2, "done");
    const struck = (kind: "waits" | "unblocks", one: TaskView) =>
      viewOn(one, [done], { tab: kind, whole: new Set(), closed: new Set([kind]), fresh: null }).rows.find((row) => row.kind === "task")?.className.includes("--resolved");
    expect(struck("waits", waiting([done]))).toBe(true);
    expect(struck("unblocks", task(1, "todo", { unblocks: ["task-2"] }))).toBe(false);
  });

  it("says who has a task, how far its own subtasks have come, and what its × takes off", () => {
    const blocker = as(epic, 2, "in-progress", {}, { assignee: "impl-1" });
    const row = viewOn(waiting([blocker]), [blocker]).rows[0];
    expect(row).toMatchObject({ kind: "task", id: "task-2", title: "Title 2", holder: { mark: null, name: "impl-1" }, remove: { label: "Stop waiting on task-2", from: "blocked-by" } });
    expect(row.kind === "task" && row.count?.text).toMatch(/^\d+\/\d+$/);
    const sub = viewOn(as(epic, 1, "todo"), [task(2, "todo", { epic: "task-1" })]).rows[1];
    expect(sub).toMatchObject({ kind: "task", count: null, remove: { label: "Take task-2 out of the subtasks", from: "subtask" } });
    expect(viewOn(task(1, "todo", { unblocks: ["task-2"] }), [task(2)], { ...NOTHING_CHOSEN, tab: "unblocks" }).rows[0]).toMatchObject({ remove: null });
  });

  it("says how far an epic has come over its tasks, and that it can be closed once they all are", () => {
    const one = as(epic, 1, "todo");
    const [open, done, dropped] = [task(2, "todo", { epic: "task-1" }), task(3, "done", { epic: "task-1" }), task(4, "cancelled", { epic: "task-1" })];
    expect(viewOn(one, [open, done]).rows[0].kind).toBe("progress");
    expect(viewOn(one, [open, done]).line?.closable).toBeNull();
    expect(viewOn(one, [done, dropped]).line?.closable).toBe("All 2 subtasks are closed. This one can be closed.");
    expect(viewOn({ ...one, facts: { ...one.facts, issuable: true } }, [done]).line?.ready).toBeNull();
    expect(viewOn(one, [done]).line?.closable).toBe("Its one subtask is closed. This one can be closed.");
    expect(viewOn(as(epic, 1, "done"), [done]).line?.closable).toBeNull();
    expect(viewOn(one, []).line?.closable).toBeNull();
  });

  it("orders an epic's open tasks as the line over them counts them, and by the queue within", () => {
    const under = (n: number, status: TaskStatus) => task(n, status, { epic: "task-1" });
    const board = boardOf(under(2, "done"), under(3, "todo"), under(4, "backlog"), under(5, "todo"), task(6), under(7, "blocked"), under(8, "in-progress"), under(9, "review"));
    const { open, closed } = subtasksOf(board, "task-1");
    expect([open, closed].map((part) => part.map((one) => one.head.id))).toEqual([["task-9", "task-8", "task-7", "task-3", "task-5", "task-4"], ["task-2"]]);
  });

  it("gives each parent its own tasks, one with none an empty list", () => {
    const board = boardOf(task(1), task(2, "todo", { epic: "task-1" }), task(3, "todo", { epic: "task-2" }), task(4, "done", { epic: "task-2" }));
    const under = (id: string) => [subtasksOf(board, id).open, subtasksOf(board, id).closed].map((part) => part.map((one) => one.head.id));
    expect(["task-1", "task-2", "task-3"].map(under)).toEqual([[["task-2"], []], [["task-3"], ["task-4"]], [[], []]]);
  });

  it("is one box: its first and its last line say so, whatever they are", () => {
    const edges = (view: LinksView) => view.rows.map((row) => [row.className.includes("--first"), row.className.includes("--last")]);
    expect(edges(viewOn(waiting([task(2)]), [task(2)]))).toEqual([[true, true]]);
    const blockers = [task(2), task(3, "done")];
    expect(edges(viewOn(waiting(blockers), blockers))).toEqual([[true, false], [false, true]]);
  });
});

describe("the tasks that name it", () => {
  const named = (n: number, places: Mention["places"] = [{ kind: "brief" }], title = false): Mention => ({ uid: task(n).head.uid, at: 1_000, title, places });
  const read = (...mentions: Mention[]): MentionsRead => ({ kind: "read", mentions });
  const chosen: LinksChoice = { ...NOTHING_CHOSEN, tab: "mentions" };
  const one = task(1, "in-progress");
  const view = (mentions: MentionsRead | null, others: TaskView[], choice = chosen, of = one) => viewOn(of, others, choice, LINKS, mentions);

  it("are the last kind, never opened by themselves, and none while not read or with no task", () => {
    const both = task(1, "todo", { unblocks: ["task-2"] });
    expect(tabs(view(read(named(3), named(2)), [task(2), task(3)], NOTHING_CHOSEN, both))).toEqual(["Unblocks 1", "Mentions 2"]);
    for (const none of [null, read()]) expect(tabs(view(none, [task(2)], NOTHING_CHOSEN, both))).toEqual(["Unblocks 1"]);
    // A task that left the board since is not counted.
    expect(tabs(view(read(named(3), named(2)), [task(2)]))).toEqual(["Mentions 1*"]);
  });

  it("chosen and not read yet, let no other list open in their place; read and none, they do", () => {
    const held = waiting([task(2)]);
    expect([tabs(view(null, [task(2)], chosen, held)), view(null, [task(2)], chosen, held).rows]).toEqual([["Waits on 1"], []]);
    expect(view(null, [task(2)], chosen, held).asShown.tab).toBe("mentions");
    expect(tabs(view(read(), [task(2)], chosen, held))).toEqual(["Waits on 1*"]);
  });

  it("stand as the board answered, the closed among the open, eight whole and of nine the first six", () => {
    const closed = task(3, "done");
    expect(said(view(read(named(3), named(2)), [task(2), closed]))).toEqual(["task-3", "task-2"]);
    const list = (n: number, choice = chosen) => view(read(...range(2, n + 1).map((at) => named(at))), range(2, n + 1).map((at) => task(at)), choice);
    expect(said(list(8))).toEqual(range(2, 9).map(key));
    expect(said(list(9))).toEqual([...range(2, 7).map(key), "3 more"]);
    expect(said(list(9, unfolded(list(9), "3 more")))).toEqual(range(2, 10).map(key));
  });

  it("say where each names it, the newest place first, which a press shows; the title is named when it is alone", () => {
    const comment = (n: number) => ({ kind: "comment" as const, n });
    const where = (...of: Parameters<typeof named>) => {
      const row = view(read(named(...of)), [task(2)]).rows[0];
      return row.kind === "task" ? [row.where, row.show, row.remove] : row;
    };
    expect(where(2)).toEqual(["in the brief", { kind: "brief" }, null]);
    expect(where(2, [comment(4)])).toEqual(["comment 4", comment(4), null]);
    expect(where(2, [comment(9), comment(4), { kind: "brief" }])).toEqual(["comment 9 and 2 more places", comment(9), null]);
    expect(where(2, [comment(9)], true)).toEqual(["comment 9 and 1 more place", comment(9), null]);
    expect(where(2, [], true)).toEqual(["in the title", null, null]);
  });

  it("not read by the board's refusal, stand with no number, and their list says why", () => {
    const off: MentionsRead = { kind: "failed", why: { kind: "board", refusal: { kind: "off" } } };
    expect(tabs(view(off, [], NOTHING_CHOSEN))).toEqual(["Mentions ?"]);
    expect(said(view(off, []))).toEqual([notReadWords({ kind: "board", refusal: { kind: "off" } }, PERSON)]);
    expect(said(view({ kind: "failed", why: null }, []))).toEqual(["The mentions were not read"]);
  });
});

describe("where the wait starts", () => {
  const blockers = [task(2), task(3)];
  const others = [...blockers, task(8), task(9)];
  const chain = (starts: number[], one = waiting(blockers), choice = NOTHING_CHOSEN) => said(viewOn(one, others, choice, { ...LINKS, chainStarts: starts.map(key) })).filter((line) => line.startsWith("The chain"));

  it("is said when it is not what the list says, every start of it", () => {
    expect(chain([8])).toEqual(["The chain starts with task-8"]);
    expect(chain([8, 9])).toEqual(["The chain starts with task-8, task-9"]);
    // One of the blockers waits on the other.
    expect(chain([3])).toEqual(["The chain starts with task-3"]);
    expect([chain([2, 3]), chain([])]).toEqual([[], []]);
  });

  it("is not said of a closed task, which nothing holds, nor under another list", () => {
    expect(chain([8], waiting(blockers, {}, "done"), { ...NOTHING_CHOSEN, tab: "waits" })).toEqual([]);
    expect(chain([8], { ...waiting(blockers), facts: { ...waiting(blockers).facts, unblocks: ["task-9"] } }, { ...NOTHING_CHOSEN, tab: "unblocks" })).toEqual([]);
  });
});
