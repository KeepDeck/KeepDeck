import { describe, expect, it } from "vitest";
import type { Change } from "../../ipc/generated/tasks/Change";
import type { HandIn } from "../../ipc/generated/tasks/HandIn";
import type { LogAuthor } from "../../ipc/generated/tasks/LogAuthor";
import type { LogChange } from "../../ipc/generated/tasks/LogChange";
import type { TaskComment } from "../../ipc/generated/tasks/TaskComment";
import type { Plan } from "../../ipc/generated/tasks/Plan";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { details } from "../../ipc/generated/tasks/feedExamples";
import type { FeedChange, FeedRun } from "./activity";
import { emptyDraft } from "./formDraft";
import { newTaskFormViewOf, NEW_TASK_WORDS } from "./newTaskFormView";
import { listViewOf } from "./listView";
import { NOT_NARROWED } from "./queryView";
import { statusMark, statusRing, taskRowViewOf } from "./taskRowView";
import {
  TASK_DETAIL_WORDS,
  menuActionDisabled,
  pickedPriority,
  pickedStatus,
  renamedTitle,
  taskDetailClassName,
  taskDetailViewOf,
  type ArtifactsRegistry,
  type OpenRead,
} from "./taskDetailView";
import { taskByKey, type HeldBoard } from "./boardView";
import type { PaletteView } from "./palette";
import { LAST_LIFE, heldAt } from "./published.test-support";
import { FIELD_WORDS } from "./words";
import { present } from "@keepdeck/plugin-api/testing";
import { momentOf } from "./moment";

const NOW = 100_000;
const ROSTER = ["lead", "impl-1", "impl-2"];
const TEAMS = [
  { id: "team-1", name: "api" },
  { id: "team-2", name: "web" },
];

/** A registry read, with these published: each once, at NOW. */
const published = (...artifacts: { id: string; title: string }[]): ArtifactsRegistry => ({ kind: "read", artifacts: artifacts.map((one) => ({ versionCount: 1, updatedAt: NOW, ...one })) });

/** How a test opens a task: what was read of it beyond the board's own
 * details, and the panel's own inputs. */
interface Opening extends Partial<OpenRead> {
  registry?: ArtifactsRegistry;
  activityOpen?: boolean;
  teams?: readonly { id: string; name: string }[];
}

/** The task `key` at `(life, version)` opened: its details as the board
 * read them then, unless the opening reads others. */
function opened(life: number, version: number, key: string, opening: Opening = {}) {
  const { registry = published(), activityOpen = false, teams = TEAMS, ...read } = opening;
  const { board } = heldAt(life, version);
  const view = present(taskByKey(board, key), `${key} at ${life}@${version}`);
  const task = details.find((one) => one.life === life && one.version === version && one.task.uid === view.head.uid)?.task ?? null;
  const open: OpenRead = { details: task, links: null, candidates: {}, refused: null, plan: null, ...read };
  return { board, panel: taskDetailViewOf(view, open, board, ROSTER, NOW, registry, activityOpen, teams) };
}

/** The task `key` opened at the last life's end (`LAST_LIFE`). */
const lastOpened = (key: string, opening: Opening = {}) => opened(LAST_LIFE.life, LAST_LIFE.version, key, opening);

/** Task-1 at 1@9 opened, with `fields` of its details in place of what the
 * board read: a log or a thread no published life holds. */
function read(fields: Partial<TaskDetails>, opening: Opening = {}) {
  const base: TaskDetails = { uid: "uid-1", id: "task-1", body: "Two pages.", bodyV: 2, comments: [], briefs: [], log: [], handIn: null };
  return opened(1, 9, "task-1", { ...opening, details: { ...base, ...fields } }).panel;
}

/** A panel's activity line by line, every run laid out. */
const laidOut = (panel: { changes: (FeedChange | FeedRun)[] }) => panel.changes.flatMap((line) => (line.kind === "run" ? line.changes : [line]));
const lines = (panel: { changes: (FeedChange | FeedRun)[] }) => laidOut(panel).map((change) => change.text);

const by = (address: string): LogAuthor => ({ kind: "role", address });
/** What the lead changed at `at`. */
const led = (change: Change, at = 1): LogChange => ({ at, by: by("lead"), change });
/** A line told apart by the title it was renamed from. */
const change = (at: number, was: string): LogChange => led({ kind: "title", was, now: "x" }, at);
const comment = (n: number, at: number): TaskComment => ({ n, at, from: "impl-1", body: `c${n}` });
const NO_LINKS = { canAddBlocker: false, canAddDependant: false, epics: [], chainStarts: [] };

describe("the open task over what the board publishes", () => {
  it("says the task's own fields, its brief, thread and log as read, and the person as you", () => {
    // Life 1 at 9: task-1, renamed and re-briefed, with one comment.
    const { panel } = opened(1, 9, "task-1");
    expect([panel.meta, panel.stamp.words]).toEqual(["by you", "updated"]);
    expect(panel.body).toBe("Two pages.");
    expect(panel.comments.map((comment) => [comment.who, comment.body])).toEqual([["you", "On it."]]);
    expect(lines(panel)).toEqual(["created the task", "renamed it, was “Write the brief”", "edited the brief (v1 → v2)"]);
    expect(panel.changes[0].who).toBe("you");
    // What waits on it, and the board's word on a handover.
    expect(panel.unblocks).toEqual([{ id: "task-2", title: "Review the brief" }]);
    expect(panel.menu.actions.find((action) => action.id === "transfer")?.refusal).toBe("A task linked by blockers stays on its team — task-2 waits on it; unlink first (blockers do not cross teams)");
  });

  it("an epic's card and its row say the same progress — after a move, and with the list filtered or the epic folded", () => {
    // Life 3: the epic task-6 holds task-1 — to do at 4, done at 10 — and task-7 from 12.
    for (const version of [4, 10, 13]) {
      const { board, panel } = opened(3, version, "task-6");
      const card = panel.epic?.progress;
      const epic = present(taskByKey(board, "task-6"), "the epic");
      expect(taskRowViewOf(epic, board, NOW, { query: NOT_NARROWED, lastMoves: new Map(), shown: [] }).epic, `at ${version}`).toEqual(card);
      // The list shows the epic over none of its tasks, and folded: it still counts all of them.
      const shown = listViewOf([epic], board, [{ id: "team-1", name: "api" }], NOW, NOT_NARROWED, new Set(), null, new Set(["uid-epic"]));
      const row = shown.find((item) => item.kind === "row" && item.line.id === "task-6");
      expect(row?.kind === "row" && row.line.epic, `at ${version}`).toEqual(card);
    }
    expect(opened(3, 13, "task-6").panel.epic?.progress).toMatchObject({ count: "1/2", label: "1 of 2 tasks done — 1 to do" });
  });

  it("says nothing of a brief, thread or log not read yet", () => {
    const { panel } = opened(1, 9, "task-1", { details: null });
    expect([panel.body, panel.bodyEmpty, panel.comments, panel.commentsEmpty, panel.changes]).toEqual([null, null, [], null, []]);
  });

  it("says it is loading until the details are read or refused, and follows the thread only once they are read", () => {
    const refused: OpenRead["refused"] = { kind: "board", refusal: { kind: "off" } };
    const said = (opening: Opening) => {
      const { panel } = opened(1, 9, "task-1", opening);
      return [panel.loading, panel.detailsRead, panel.readRefusal !== null];
    };
    expect(said({ details: null })).toEqual(["Loading…", false, false]);
    expect(said({ details: null, refused })).toEqual([null, false, true]);
    expect(said({})).toEqual([null, true, false]);
    // Read once, then refused as it was asked again: what was read stands.
    expect(said({ refused })).toEqual([null, true, true]);
  });

  it("names its blockers from its facts, and offers the moves and pickers the board answered", () => {
    const links = { canAddBlocker: true, canAddDependant: false, epics: [], chainStarts: [] };
    const { panel } = opened(1, 9, "task-2", { links, candidates: { "blocked-by": ["task-1"] } });
    expect(panel.blockers.map((blocker) => [blocker.id, blocker.ring.label, blocker.resolved, blocker.removeLabel])).toEqual([["task-1", "To do", false, "Stop waiting on task-1"]]);
    expect(panel.blockersEmpty).toBeNull();
    expect(panel.statusOptions.map((option) => option.value)).toEqual(["blocked", "backlog", "todo", "in-progress", "review", "done", "cancelled"]);
    expect([panel.canAddBlocker, panel.canAddDependant, panel.unblocksShown]).toEqual([true, false, false]);
    expect(panel.palette("blocked-by").sections[0]?.items.map((item) => item.value)).toEqual(["task-1"]);
    expect(panel.palette("blocks").sections).toEqual([]);
  });

  it("shows an epic's tasks and progress, greys the closes its open work refuses, and offers its own pickers", () => {
    // Life 3 at 4: the epic task-6 holds task-1, to do.
    const { panel } = opened(3, 4, "task-6", { links: { ...NO_LINKS, admitsTask: true } });
    expect(panel.kindChip).toBe("EPIC");
    expect(panel.epic).toMatchObject({ progress: { count: "0/1" }, tasks: [{ id: "task-1" }], addNew: "New task in the epic", addExisting: "Add an existing task" });
    expect(panel.statusOptions.filter((option) => option.refusal !== null).map((option) => option.value)).toEqual(["done", "cancelled"]);
    expect(panel.statusNote).toBe("This epic still has open work — task-1 (to do); close or move it first");
    expect(panel.parent).toBeNull();
    // Its task, under it, with the epics the board says it could go under.
    const under = opened(3, 4, "task-1", { links: NO_LINKS }).panel;
    expect(under.parent).toMatchObject({ words: "task-6 · Ship the docs", picks: false, open: { label: "Open the epic task-6", id: "task-6" }, detach: { to: "" } });
  });

  it("lists an epic's tasks in the order the list draws them under it", () => {
    // The last life, task-9 done: first in the queue still, and in the
    // list's last group.
    const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
    const nine = present(taskByKey(board, "task-9"), "task-9");
    const moved: HeldBoard = { ...board, tasks: { ...board.tasks, [nine.head.uid]: { ...nine, head: { ...nine.head, status: "done" } } } };
    const open: OpenRead = { details: null, links: null, candidates: {}, refused: null, plan: null };
    const panel = taskDetailViewOf(present(taskByKey(moved, "task-1"), "task-1"), open, moved, ROSTER, NOW, published(), false, TEAMS);
    expect(panel.epic?.tasks.map((task) => task.id)).toEqual(["task-2", "task-9"]);
  });

  it("says a task can start now when the board says it is issuable", () => {
    // Life 3 at 4: task-4 waits on nothing, to do.
    expect(opened(3, 4, "task-4").panel.blockersEmpty).toBe("none — can start now");
    // The board's word alone: to do, waiting on nothing shown, and not issuable.
    const { board } = heldAt(3, 4);
    const view = present(taskByKey(board, "task-4"), "task-4");
    const held = { ...view, facts: { ...view.facts, issuable: false } };
    const open: OpenRead = { details: null, links: null, candidates: {}, refused: null, plan: null };
    expect(taskDetailViewOf(held, open, board, ROSTER, NOW, published(), false, TEAMS).blockersEmpty).toBe("none");
  });

  it("says a copy's source is no longer on the board", () => {
    // Life 3 at 19: task-8's source, task-5, was taken away by another's write.
    expect(opened(3, 19, "task-8").panel.copies).toEqual([{ label: "Copied from", tasks: [], gone: "a task no longer on the board" }]);
  });

  it("says where a copy came from and its copies, and refuses handing over closed work", () => {
    // Life 2 at 16: task-4 is task-1's copy.
    expect(opened(2, 16, "task-4").panel.copies).toEqual([{ label: "Copied from", tasks: [{ id: "task-1", title: "Write the whole brief" }], gone: null }]);
    expect(opened(2, 16, "task-1").panel.copies).toEqual([{ label: "Copies", tasks: [{ id: "task-4", title: "Write the whole brief" }], gone: null }]);
    // Life 3 at 10: task-1 is done.
    const done = opened(3, 10, "task-1").panel;
    expect(done.menu.actions.find((action) => action.id === "transfer")?.refusal).toBe("A done task has nothing left to hand over — duplicate it to start the work again elsewhere");
  });

  it("says nothing of copies for a task that is no copy and has none", () => {
    expect(opened(3, 3, "task-4").panel.copies).toEqual([]);
  });
});

describe("task panel and form words and classes", () => {
  it("names the panel after its task and widens only when it fills the stage", () => {
    expect(TASK_DETAIL_WORDS.panel("task-4")).toBe("Task task-4");
    expect(TASK_DETAIL_WORDS.handOver("task-4", null, "lead")).toBe("The board tells no one: ask the lead to hand task-4 over");
    expect(TASK_DETAIL_WORDS.handOver("task-4", "impl-1", "lead")).toBe("The board tells no one: ask the lead to start impl-1 on task-4");
    expect(TASK_DETAIL_WORDS.handOver("task-4", "lead", "lead")).toBe("The board tells no one: ask the lead to start on task-4");
    expect(taskDetailClassName(false)).toBe("tasks__detail");
    expect(taskDetailClassName(true)).toBe("tasks__detail tasks__detail--wide");
  });

  it("the form and the panel offer the same rows for the same choice, and share one set of field names", () => {
    // The last life: task-5 carries the artifact kd-tasks.
    const { panel } = lastOpened("task-5", { registry: published({ id: "kd-tasks", title: "KeepDeck Tasks" }) });
    // Life 3 at 4: task-1 is under the open epic task-6, held by nobody.
    const registry = published({ id: "kd-tasks", title: "KeepDeck Tasks" });
    const card = opened(3, 4, "task-1", { links: NO_LINKS, registry }).panel;
    const form = newTaskFormViewOf(ROSTER, heldAt(3, 4).board, TEAMS[0], registry);
    const draft = { ...emptyDraft("normal"), parent: "task-6" };
    const rows = (view: PaletteView) => view.sections.map((section) => [section.title, section.items.map(({ value, name, chosen, key }) => ({ value, name, chosen, key }))]);
    for (const kind of ["epic", "assignee", "artifact"] as const) expect(rows(form.palette(kind, draft))).toEqual(rows(card.palette(kind)));
    expect(form.picked(draft)).toMatchObject({ epic: card.parent?.words, assignee: card.assignee });
    expect(FIELD_WORDS).toEqual({ team: "Team", title: "Title", brief: "Brief", status: "Status", priority: "Priority", assignee: "Assignee", kind: "Type", epic: "Epic", labels: "Labels", blockedBy: "Blocked by", artifacts: "Artifacts" });
    // The detach tooltip and its accessible label say the same word.
    expect(panel.artifacts[0].detachLabel).toBe(`${TASK_DETAIL_WORDS.detach} kd-tasks`);
    // Beside its word, the ring is a picture only — the word names it.
    expect(panel.statusOptions[0].ring).toEqual({ ...statusRing(panel.statusOptions[0].value), decorative: true });
  });

  it("a pick asks for nothing when it changes nothing, nor for what the picker does not offer", () => {
    const statuses = [{ value: "todo" as const }, { value: "in-progress" as const }];
    expect(pickedStatus("todo", "todo", statuses)).toBeNull();
    expect(pickedStatus("todo", "in-progress", statuses)).toBe("in-progress");
    // A status the board offers no move to, or no status at all.
    expect(pickedStatus("todo", "done", statuses)).toBeNull();
    expect(pickedStatus("todo", "someday", statuses)).toBeNull();
    const priorities = [{ value: "normal" as const }, { value: "high" as const }];
    expect(pickedPriority("normal", "normal", priorities)).toBeNull();
    expect(pickedPriority("normal", "high", priorities)).toBe("high");
    expect(pickedPriority("normal", "urgent", priorities)).toBeNull();
  });

  it("names the form's own buttons", () => {
    expect([NEW_TASK_WORDS.panel, NEW_TASK_WORDS.discard, NEW_TASK_WORDS.create]).toEqual(["New task", "Discard", "Create task"]);
  });

  it("renames to the typed title — nothing for an empty one, or for the title the edit began with", () => {
    expect(renamedTitle("Draft", "  Draft the skill ")).toBe("Draft the skill");
    expect(renamedTitle("Draft", "   ")).toBeNull();
    // Untouched since it began: no write, even if the title changed meanwhile.
    expect(renamedTitle("Draft", " Draft ")).toBeNull();
  });
});

describe("the panel's status, its words and its people", () => {
  it("offers the person every status, in board order, each in its hue", () => {
    const { panel } = opened(1, 9, "task-2");
    expect(panel.status).toBe("todo");
    expect(panel.statusOptions.map((o) => `${o.value}:${o.tone}`)).toEqual([
      "blocked:failed",
      "backlog:none",
      "todo:none",
      "in-progress:working",
      "review:waiting",
      "done:done",
      "cancelled:none",
    ]);
  });

  it("says who closed a task and when, from its last move and not its last change", () => {
    const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
    const two = present(taskByKey(board, "task-2"), "task-2");
    const lead: LogAuthor = { kind: "role", address: "lead" };
    const line = (status: TaskStatus, by: LogAuthor, created = false) => {
      // Closed an hour ago, commented on a minute ago.
      const closed = { ...two, head: { ...two.head, status, updated: NOW - 60_000, moved: { at: NOW - 3_600_000, by, created } } };
      const open: OpenRead = { details: null, links: null, candidates: {}, refused: null, plan: null };
      const { stamp } = taskDetailViewOf(closed, open, board, ROSTER, NOW, published(), false, TEAMS);
      return [stamp.words, stamp.who, stamp.at.age].filter((part) => part !== null).join(" ");
    };
    expect(line("done", lead)).toBe("done by lead, 1h ago");
    expect(line("cancelled", lead)).toBe("cancelled by lead, 1h ago");
    expect(line("done", { kind: "person" })).toBe("done by you, 1h ago");
    expect(line("done", lead, true)).toBe("created by lead, 1h ago");
    expect(line("review", lead)).toBe("updated 1m ago");
  });

  it("says the last hand-in in the head while the task is in review and among its properties after, and a closer's name once", () => {
    const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
    const two = present(taskByKey(board, "task-2"), "task-2");
    const [handedIn, moved] = [NOW - 60_000, NOW - 20_000];
    const card = (status: TaskStatus, then: HandIn["then"]) => {
      const view = { ...two, head: { ...two.head, status, moved: { at: moved, by: by("lead"), created: false } } };
      const base: TaskDetails = { uid: "uid-2", id: "task-2", body: "", bodyV: 1, comments: [], briefs: [], log: [], handIn: { by: by("impl-1"), at: handedIn, round: 1, comment: null, then } };
      const open: OpenRead = { details: base, links: null, candidates: {}, refused: null, plan: null };
      const { handIn } = taskDetailViewOf(view, open, board, ROSTER, NOW, published(), false, TEAMS);
      return [handIn?.place, handIn?.words.then];
    };
    expect(card("review", null)).toEqual(["head", null]);
    expect(card("in-progress", { by: by("lead"), at: moved, kind: "sendBack" })).toEqual(["props", "sent back by lead 40s later"]);
    // "done by lead" stands under its heading.
    expect(card("done", { by: by("lead"), at: moved, kind: "accept" })).toEqual(["props", "accepted 40s later"]);
    expect(read({}).handIn).toBeNull();
  });

  it("strikes a cancelled task's title, and no other's", () => {
    // The last life: task-3 cancelled, task-7 done.
    expect(lastOpened("task-3").panel.titleClassName).toContain("tasks__detail-title--cancelled");
    expect(lastOpened("task-7").panel.titleClassName).not.toContain("cancelled");
  });

  it("words its meta, its ring, its blockers, the thread and the log", () => {
    // Life 1 at 9: task-2, the person's, last moved at 1040; it waits on task-1.
    const { panel } = opened(1, 9, "task-2");
    expect([panel.meta, panel.stamp.words, panel.stamp.at.age]).toEqual(["by you", "updated", "1m ago"]);
    // No word stands beside it in the head: it says the status itself.
    expect(panel.statusRing).toEqual(statusRing("todo"));
    expect(statusMark("todo")).toEqual({ ...statusRing("todo"), decorative: true });
    expect(panel.blockers).toEqual([{ id: "task-1", title: "Write the whole brief", ring: statusRing("todo"), resolved: false, className: "kd-tag kd-tag--outline tasks__tag--blocking", removeLabel: "Stop waiting on task-1" }]);
    const worded = read({
      briefs: [{ v: 1, body: "One page." }],
      comments: [{ n: 1, at: NOW - 60_000, from: "user", body: "go" }],
      log: [
        led({ kind: "assignee", was: null, now: "impl-1" }, NOW - 3_600_000),
        { at: NOW - 60_000, by: by("impl-1"), change: { kind: "body", versions: { was: 1, now: 2 } } },
      ],
    });
    expect(worded.changes.slice(1).map(({ key: _key, ...rest }) => rest)).toEqual([
      { kind: "change", who: "lead", text: "assigned it to impl-1", at: momentOf(NOW - 3_600_000, NOW), brief: null },
      { kind: "change", who: "impl-1", text: "edited the brief (v1 → v2)", at: momentOf(NOW - 60_000, NOW), brief: { v: 1, was: "One page.", now: "Two pages." } },
    ]);
    expect(worded.comments).toEqual([{ n: 1, name: "comment 1", mine: true, who: "you", at: momentOf(NOW - 60_000, NOW), body: "go" }]);
  });

  it("says a task with no brief has the title alone, and names an assignee who left the roster", () => {
    // Life 1 at 3: task-1, made with no brief.
    expect(opened(1, 3, "task-1").panel.bodyEmpty).toBe("No brief — the title is all there is");
    // The last life: task-5 is held by tester-1, whom the roster does not name.
    expect(ROSTER).not.toContain("tester-1");
    const { panel } = lastOpened("task-5");
    expect(panel.assignee).toBe("tester-1");
    expect(panel.palette("assignee").sections[0].items[0]).toMatchObject({ value: "tester-1", chosen: true, aside: "not on the team" });
  });
});

describe("the panel of an epic and its tasks", () => {
  it("an epic's card: its chip, its tasks and progress, the adds — and no epic of its own", () => {
    // Life 3 at 4: the epic task-6 holds task-1; task-4 could go under it.
    const { panel } = opened(3, 4, "task-6", { links: { ...NO_LINKS, admitsTask: true }, candidates: { "epic-task": ["task-4"] } });
    expect(panel.parent).toBeNull();
    expect(panel.epic).toMatchObject({ heading: "Tasks of the epic", empty: null, addNew: "New task in the epic", addExisting: "Add an existing task" });
    expect(panel.epic?.tasks.map((t) => [t.id, t.holder.mark, t.holder.name, t.priority, t.className])).toEqual([["task-1", "–", "unassigned", null, "tasks__epic-task tasks__epic-task--todo"]]);
    // No word stands beside the ring there: it says the status itself.
    expect(panel.epic?.tasks[0]?.ring).toEqual(statusRing("todo"));
    expect(panel.palette("epic-task").sections.map((section) => section.items.map((item) => item.value))).toEqual([["task-1"], ["task-4"]]);
    // With no task the board would let in, no Add an existing task.
    expect(opened(3, 4, "task-6", { links: { ...NO_LINKS, admitsTask: false } }).panel.epic?.addExisting).toBeNull();
    // The last life: under the epic task-1, the urgent task-9 first, then
    // task-2, held by impl-1.
    expect(lastOpened("task-1").panel.epic?.tasks.map((t) => [t.id, t.holder.name, t.priority?.label])).toEqual([
      ["task-9", "unassigned", "High priority"],
      ["task-2", "impl-1", undefined],
    ]);
  });

  it("a closed epic takes no new task, and its tasks are not reopened under it", () => {
    // The last life: the epic task-7, done with task-8 under it.
    expect(lastOpened("task-7").panel.epic?.addNew).toBeNull();
    expect(lastOpened("task-1").panel.epic?.addNew).toBe("New task in the epic");
    const under = lastOpened("task-8").panel;
    // Every status is offered, in the picker's order; the open ones refused.
    expect(under.statusOptions.map((o) => o.value)).toEqual(["blocked", "backlog", "todo", "in-progress", "review", "done", "cancelled"]);
    expect(under.statusOptions.filter((o) => o.refusal !== null).map((o) => o.value)).toEqual(["blocked", "backlog", "todo", "in-progress", "review"]);
    expect(under.statusNote).toBe("The epic task-7 is closed — open work enters no closed epic; reopen task-7 first");
    // Its field says so too, apart from the title that may be cut; an open one says nothing.
    expect(under.parent?.closed).toBe("Done");
    expect(lastOpened("task-2").panel.parent?.closed).toBeNull();
  });

  it("an epic with no tasks says so", () => {
    // Life 3 at 3: the epic task-6, nothing under it yet.
    const epic = present(opened(3, 3, "task-6", { links: { ...NO_LINKS, admitsTask: false } }).panel.epic, "the epic view");
    expect(epic.empty).toBe("No tasks under it yet");
    expect(epic.tasks).toEqual([]);
    expect(epic.addExisting).toBeNull();
    expect(epic.addNew).toBe("New task in the epic");
    expect(opened(3, 4, "task-6").panel.epic?.empty).toBeNull();
  });

  it("refuses nothing and says nothing once the epic's work is closed", () => {
    // Life 3 at 11: task-1, its one task, is done.
    const { panel } = opened(3, 11, "task-6");
    expect(panel.statusOptions.every((o) => o.refusal === null)).toBe(true);
    expect(panel.statusNote).toBeNull();
  });

  it("work's Epic field: where it stands, whether it could go elsewhere, and the × to leave", () => {
    // Life 3 at 3: task-1 under no epic, task-6 open.
    const loose = opened(3, 3, "task-1", { links: { ...NO_LINKS, epics: ["task-6"] } }).panel;
    expect(loose.parent).toEqual({ words: "No epic", picks: true, closed: null, open: null, detach: null });
    expect(loose.palette("epic").sections.flatMap((section) => section.items.map((row) => row.value))).toEqual(["", "task-6"]);
    expect(loose.kindChip).toBeNull();
    expect(loose.epic).toBeNull();
    // Life 3 at 4: under task-6, it can be taken out.
    expect(opened(3, 4, "task-1", { links: NO_LINKS }).panel.parent?.detach?.label).toBe("Take out of the epic task-6");
  });

  it("with nowhere else to go the Epic is words, not a button — under none with none open", () => {
    expect(opened(1, 9, "task-1", { links: NO_LINKS }).panel.parent).toEqual({ words: "No epic", picks: false, closed: null, open: null, detach: null });
  });

  it("says in the activity that a task was put under an epic", () => {
    // Life 3 at 5: task-1 was put under task-6.
    expect(lines(opened(3, 5, "task-1").panel)).toContain("put it under the epic task-6");
  });
});

describe("the panel's artifacts and labels", () => {
  it("titles attached artifacts the registry knows, keeps unknown slugs, offers only what is not yet attached", () => {
    const registry = published({ id: "kd-tasks", title: "KeepDeck Tasks" }, { id: "kd-tasks-ui", title: "UI prototypes" });
    // The last life: task-5 carries kd-tasks and gone.
    const { panel } = lastOpened("task-5", { registry });
    expect(panel.artifacts).toEqual([
      { slug: "kd-tasks", title: "KeepDeck Tasks", version: "v1 · now", known: true, className: "tasks__link", openTitle: "Open in the browser — KeepDeck Tasks (kd-tasks)", detachLabel: "Detach kd-tasks" },
      { slug: "gone", title: "gone", version: null, known: false, className: "tasks__link tasks__link--gone", openTitle: "No longer published — gone", detachLabel: "Detach gone" },
    ]);
    expect(panel.canAttach).toBe(true);
    expect(panel.palette("artifact").sections.map((section) => section.items.map((row) => [row.name, row.chosen]))).toEqual([
      [["KeepDeck Tasks", true], ["gone", true]],
      [["UI prototypes", false]],
    ]);
    expect(panel.attachEmpty).toBeNull();
    // Nothing published: said where the task has none, not beside its chips.
    expect(lastOpened("task-5", { registry: published() }).panel.attachEmpty).toBeNull();
    expect(lastOpened("task-2", { registry: published() }).panel.attachEmpty).toEqual({ text: "none", title: "Nothing published in this workspace yet" });
  });

  it("says the version and the age of an attached one", () => {
    const registry: ArtifactsRegistry = { kind: "read", artifacts: [{ id: "kd-tasks", title: "KeepDeck Tasks", versionCount: 3, updatedAt: NOW - 90 * 60_000 }] };
    expect(lastOpened("task-5", { registry }).panel.artifacts.map(({ version }) => version)).toEqual(["v3 · 1h ago", null]);
  });

  it("offers what the brief or a comment names and the task does not hold, and nothing no longer published", () => {
    const registry = published({ id: "auth-flow", title: "The flow" }, { id: "kd-tasks", title: "KeepDeck Tasks" }, { id: "limits", title: "Limits" });
    const comments: TaskComment[] = [{ n: 1, at: 1, from: "lead", body: "And `limits`, by auth-flow." }];
    const named = (fields: Partial<TaskDetails>) => read(fields, { registry }).named;
    expect(named({ body: "See kd-tasks and old-plan.", comments })).toEqual({
      heading: "Named in the text",
      artifacts: [
        { slug: "kd-tasks", title: "KeepDeck Tasks", openTitle: "Open in the browser — KeepDeck Tasks (kd-tasks)", attachLabel: "Attach kd-tasks" },
        { slug: "limits", title: "Limits", openTitle: "Open in the browser — Limits (limits)", attachLabel: "Attach limits" },
        { slug: "auth-flow", title: "The flow", openTitle: "Open in the browser — The flow (auth-flow)", attachLabel: "Attach auth-flow" },
      ],
    });
    expect(named({ body: "The limits." })).toBeNull();
    // Task-5 holds kd-tasks already, and the deleted "gone".
    const held = present(taskByKey(lastOpened("task-5").board, "task-5"), "task-5").head;
    const details: TaskDetails = { uid: held.uid, id: "task-5", body: "See kd-tasks, `gone` and auth-flow.", bodyV: 1, comments: [], briefs: [], log: [], handIn: null };
    expect(lastOpened("task-5", { registry, details }).panel.named?.artifacts.map(({ slug }) => slug)).toEqual(["auth-flow"]);
  });

  it("with the feature off says so, and does not call an attached artifact unpublished", () => {
    const { panel } = lastOpened("task-5", { registry: { kind: "off" } });
    expect(panel.artifacts.map(({ known, openTitle }) => [known, openTitle])).toEqual([
      [false, "Artifacts are off — kd-tasks"],
      [false, "Artifacts are off — gone"],
    ]);
    expect(panel.artifacts.map((artifact) => artifact.className)).toEqual(["tasks__link", "tasks__link"]);
    expect(panel.canAttach).toBe(false);
    expect(panel.attachEmpty).toEqual({ text: "Artifacts are off", title: "Turn on Fleet artifacts in Settings → General" });
  });

  it("calls nothing gone while the registry is not read, and says so once it refused", () => {
    const shown = (kind: "reading" | "failed") => {
      const { panel } = lastOpened("task-5", { registry: { kind } });
      return { chips: panel.artifacts.map(({ className, openTitle }) => [className, openTitle]), said: panel.attachEmpty?.text ?? null, canAttach: panel.canAttach };
    };
    expect(shown("reading")).toEqual({ chips: [["tasks__link", "kd-tasks"], ["tasks__link", "gone"]], said: null, canAttach: false });
    expect(shown("failed")).toEqual({
      chips: [["tasks__link", "Artifacts cannot be read — kd-tasks"], ["tasks__link", "Artifacts cannot be read — gone"]],
      said: "Artifacts cannot be read",
      canAttach: false,
    });
  });

  it("lists the task's labels, and picks among the team's with what is typed", () => {
    // Life 1 at 11: task-1 labelled docs, the team's one label.
    const labelled = opened(1, 11, "task-1").panel;
    expect(labelled.labels).toEqual([{ label: "docs", removeLabel: "Remove docs" }]);
    const rows = (view: PaletteView) => view.sections.map((section) => section.items.map((row) => row.value));
    expect(rows(labelled.palette("label"))).toEqual([["docs"], []]);
    expect(rows(opened(1, 11, "task-2").panel.palette("label"))).toEqual([[], ["docs"]]);
    expect(labelled.palette("label", { of: "Row", kept: "row", problem: null }).made?.row.name).toBe("Create label “row”");
    // The last life: team-2's task-6 carries as many as a task may.
    const cap = heldAt(LAST_LIFE.life, LAST_LIFE.version).board.facts.caps.labels;
    expect(lastOpened("task-6").panel.palette("label").note).toBe(`A task holds ${cap} labels. Take one off to add another`);
  });
});

describe("what was said, and what was changed, apart", () => {
  it("lists what was said oldest first, and what was done oldest first, from the making on", () => {
    expect(read({ comments: [comment(1, 2), comment(2, 3)] }).comments.map((c) => c.body)).toEqual(["c1", "c2"]);
    expect(lines(read({ log: [change(1, "a"), change(2, "b")] }))).toEqual(["created the task", "renamed it, was “a”", "renamed it, was “b”"]);
  });

  it("shows the comments always, the activity shut until its heading opens it", () => {
    const fields = { log: [change(1, "a")], comments: [comment(1, 2)] };
    const shut = read(fields);
    expect(shut.activity).toEqual({ label: "Activity", open: false });
    expect(shut.comments).toHaveLength(1);
    expect(read(fields, { activityOpen: true }).activity).toEqual({ label: "Activity", open: true });
  });

  it("names an artifact in the activity by its title, when the registry knows it", () => {
    const log = [led({ kind: "artifacts", was: [], now: ["kd-tasks", "gone"] })];
    expect(lines(read({ log }, { registry: published({ id: "kd-tasks", title: "KeepDeck Tasks" }) }))).toContain("added artifacts KeepDeck Tasks, gone");
  });

  it("says a copy's two ends in the activity, the copy's own as its making", () => {
    // Life 2 at 16: task-4 was copied from task-1.
    expect(lines(opened(2, 16, "task-1").panel)).toContain("copied it to task-4");
    const copy = lines(opened(2, 16, "task-4").panel);
    expect(copy[0]).toBe("created it as a copy of task-1");
    expect(copy).not.toContain("copied it from task-1");
  });

  it("shows every comment and every change, however many — nothing is cut", () => {
    expect(read({ log: Array.from({ length: 520 }, (_, i) => change(i * 100_000, `s${i}`)) }).changes).toHaveLength(521);
    expect(read({ comments: Array.from({ length: 250 }, (_, i) => comment(i + 1, i)) }).comments).toHaveLength(250);
  });
});

describe("the open task's menu", () => {
  it("offers its key to copy, Rename, the two links, Duplicate and Transfer — each refused, with why, where it cannot be done", () => {
    // Life 1 at 5: task-1 alone on the board.
    const { panel } = opened(1, 5, "task-1", { links: NO_LINKS });
    expect(panel.menu).toEqual({
      label: "More for task-1",
      actions: [
        { id: "copy-id", label: "Copy task-1", refusal: null, opens: null },
        { id: "rename", label: "Rename", refusal: null, opens: null },
        { id: "blocked-by", label: "Blocked by…", refusal: "No task on its team it could wait on", opens: { kind: "palette", palette: "blocked-by" } },
        { id: "blocks", label: "Blocks…", refusal: "No task on its team could wait on it", opens: { kind: "palette", palette: "blocks" } },
        { id: "duplicate", label: "Duplicate", refusal: null, opens: { kind: "duplicate" } },
        { id: "transfer", label: "Transfer", refusal: null, opens: { kind: "transfer", team: null } },
      ],
    });
    // Only the other teams are offered.
    expect(panel.transfer.options).toEqual([{ value: "team-2", label: "web" }]);
    expect(panel.transfer.pick.sections.flatMap((section) => section.items.map((row) => row.name))).toEqual(["web"]);
    const alone = opened(1, 5, "task-1", { links: NO_LINKS, teams: [TEAMS[0]] }).panel;
    expect(alone.menu.actions.find((a) => a.id === "transfer")?.refusal).toBe("No other team in this workspace");
  });

  it("asks with the board's plan of the act, and lets nothing be agreed to before it is read or on another act's", () => {
    const copy: Plan = { act: "copy", lands: "backlog", epic: null, leavesEpic: null };
    const transfer: Plan = { act: "transfer", movers: [{ id: "task-1", was: "todo", lands: "todo", holder: null, stops: false }], leavesEpic: null };
    const asked = (plan: Plan | null) => {
      const { panel } = opened(1, 5, "task-1", { plan });
      return { copy: panel.duplicate, transfer: panel.transfer.confirm("web") };
    };
    expect(asked(copy).copy).toMatchObject({ title: "Duplicate task-1", confirm: "Duplicate", ready: true });
    expect(asked(copy).copy.message).toContain("in Backlog");
    expect(asked(transfer).transfer).toMatchObject({ title: "Transfer task-1", confirm: "Move", ready: true });
    expect(asked(transfer).transfer.message).toContain("Move task-1 to web?");
    for (const waits of [asked(null).copy, asked(null).transfer, asked(transfer).copy, asked(copy).transfer]) {
      expect(waits).toMatchObject({ message: "Loading…", ready: false });
    }
  });

  it("holds back what the board refuses, and a second copy while one is on its way — only that", () => {
    const action = (id: "duplicate" | "transfer" | "rename", refusal: string | null = null) => ({ id, label: id, refusal, opens: null });
    expect(menuActionDisabled(action("transfer", "no other team"), false)).toBe(true);
    expect(menuActionDisabled(action("duplicate"), true)).toBe(true);
    expect(menuActionDisabled(action("duplicate"), false)).toBe(false);
    expect(menuActionDisabled(action("rename"), true)).toBe(false);
  });
});

describe("linking tasks from the open one", () => {
  it("offers, in a palette that names what is picked, the tasks it could wait on", () => {
    // Life 3 at 6: task-1 in progress, which task-4 could wait on.
    const palette = opened(3, 6, "task-4", { candidates: { "blocked-by": ["task-1"] } }).panel.palette("blocked-by");
    expect([palette.label, palette.placeholder]).toEqual(["Blocked by", "Find a task task-4 waits on…"]);
    expect(palette.sections.map((section) => [section.title, section.items.map((row) => [row.key, row.name])])).toEqual([
      ["The team's tasks", [["task-1", "Write the whole brief"]]],
    ]);
  });

  it("offers nothing as read until the board answered", () => {
    expect(opened(3, 6, "task-4").panel.palette("blocked-by").read).toBe(false);
    expect(opened(3, 6, "task-4", { candidates: { "blocked-by": [] } }).panel.palette("blocked-by").read).toBe(true);
  });

  it("offers the other side too: what could wait on it", () => {
    const palette = opened(3, 5, "task-4", { candidates: { blocks: ["task-1"] } }).panel.palette("blocks");
    expect(palette.placeholder).toBe("Find a task that waits on task-4…");
    expect(palette.sections[0].items.map((item) => item.value)).toEqual(["task-1"]);
  });

  it("puts both in the task's menu, each refused with its reason when nothing could be linked", () => {
    const actions = (panel: { menu: { actions: { id: string; refusal: string | null }[] } }) =>
      panel.menu.actions.filter((a) => a.id === "blocked-by" || a.id === "blocks").map((a) => a.refusal);
    const lone = opened(3, 4, "task-4", { links: NO_LINKS }).panel;
    expect(actions(lone)).toEqual([TASK_DETAIL_WORDS.nothingToWaitOn, TASK_DETAIL_WORDS.nothingWaitsOn]);
    expect([lone.canAddBlocker, lone.canAddDependant]).toEqual([false, false]);
    // Nothing waits on it and nothing could: no Unblocks row. Something
    // could: the row is drawn, its + the way to add the first.
    expect([lone.unblocksShown, lone.unblocksEmpty]).toEqual([false, "none"]);
    const linkable = opened(3, 4, "task-4", { links: { ...NO_LINKS, canAddBlocker: true, canAddDependant: true } }).panel;
    expect(actions(linkable)).toEqual([null, null]);
    expect([linkable.unblocks, linkable.unblocksShown, linkable.unblocksEmpty]).toEqual([[], true, "none"]);
    // Something waits on it: nothing empty to say.
    expect(opened(1, 9, "task-1").panel.unblocksEmpty).toBeNull();
  });
});
