import { describe, expect, it } from "vitest";
import { createCommandRegistry, type CommandArgs, type CommandSource, type RawArgs } from "../../domain/commands";
import type { WriteSource } from "../../domain/lifecycle";
import { WORKER_STEPS } from "../../ipc/generated/tasks/ladder";
import { STATUS_ARG, registerTaskCommands } from "./taskCommands";
import { createTasksService } from "./tasksService";
import { NO_PANE, fakeStore, from, teamedWorkspaces } from "./testSupport";
import { booleanOf, listOf, numberOf, recordsOf, recordOf, stringOf } from "../../testing/values.test-support";

function setup(forgotten: (source: WriteSource) => boolean = () => false) {
  const workspaces = teamedWorkspaces();
  const store = fakeStore();
  const tasks = createTasksService({ workspaces: () => workspaces, store: store.port, now: () => 42 });
  const registry = createCommandRegistry();
  const dispose = registerTaskCommands(registry, { tasks, workspaces: () => workspaces, forgotten });
  const run = async (id: string, args: CommandArgs, source: CommandSource) => {
    const result = await registry.execute(id, args, source);
    if (!result.ok) throw new Error(result.error.message);
    return recordOf(result.value, "command result");
  };
  // What a transport may hand over — an MCP client can send any JSON.
  const refused = async (id: string, args: RawArgs, source: CommandSource) => {
    const result = await registry.execute(id, args, source);
    if (result.ok) throw new Error(`expected a refusal, got ${JSON.stringify(result.value)}`);
    return result.error.message;
  };
  return { registry, tasks, store, run, refused, dispose };
}

const LEAD = from("pane-1");
const IMPL1 = from("pane-2");
const IMPL2 = from("pane-3");
const OTHER_LEAD = from("pane-5");
const LONER = from("pane-7");

describe("task.update's status words", () => {
  it("name every step the domain gives an assignee, read off the same table", () => {
    for (const [from, to] of WORKER_STEPS) expect(STATUS_ARG).toContain(`${from} → ${to}`);
    expect(STATUS_ARG).toContain("review → done");
  });
});

describe("task commands — the lifecycle's fence", () => {
  it("takes nothing from a pane the lifecycle is closing, and is open to the rest", async () => {
    const { refused, run } = setup((source) => source.pane === "pane-2");
    expect(await refused("task.create", { title: "late" }, IMPL1)).toContain("being closed");
    expect(await refused("task.list", { status: "todo" }, IMPL1)).toContain("being closed");
    expect(await run("task.create", { title: "fine" }, LEAD)).toMatchObject({ id: expect.any(String) });
  });
});

describe("task commands", () => {
  it("registers eleven commands and unregisters them together", () => {
    const { registry, dispose } = setup();
    expect(registry.list().map((c) => c.id).sort()).toEqual([
      "task.brief",
      "task.comment",
      "task.create",
      "task.duplicate",
      "task.get",
      "task.history",
      "task.list",
      "task.search",
      "task.since",
      "task.transfer",
      "task.update",
    ]);
    dispose();
    expect(registry.list()).toEqual([]);
  });

  it("refuses a caller it cannot place: no pane at all, or a pane on no team", async () => {
    const { refused } = setup();
    expect(await refused("task.create", { title: "x" }, NO_PANE)).toContain("not attached to one");
    expect(await refused("task.create", { title: "x" }, LONER)).toContain("on no team");
    expect(await refused("task.list", { status: "todo" }, LONER)).toContain("on no team");
  });

  it("the lead creates an assigned task and is told the board tells nobody", async () => {
    const { run } = setup();
    const created = await run("task.create", { title: "Draft the skill", assignee: "impl-1", priority: "high" }, LEAD);
    expect(created).toMatchObject({ id: "task-1", teamId: "team-1", status: "todo", priority: "high", assignee: "impl-1" });
    expect(created.note).toContain("tells nobody");
    expect(created.note).toContain("mail.send");
    expect(created.note).toContain("task-1");
    const pooled = await run("task.create", { title: "Anyone" }, LEAD);
    expect(pooled.note).toContain("pool");
  });

  it("a working role's refusals come back as sentences naming the lead", async () => {
    const { refused, run } = setup();
    expect(await refused("task.create", { title: "x", assignee: "impl-2" }, IMPL1)).toContain("lead's to set");
    await run("task.create", { title: "Theirs", assignee: "impl-2" }, LEAD);
    expect(await refused("task.update", { id: "task-1", status: "in-progress" }, IMPL1)).toContain("that task is impl-2's");
    await run("task.update", { id: "task-1", status: "in-progress" }, IMPL2);
    await run("task.update", { id: "task-1", status: "review" }, IMPL2);
    expect(await refused("task.update", { id: "task-1", status: "done" }, IMPL2)).toContain("is lead's");
  });

  it("duplicates a task as a fresh one, and says what a working role's copy could not carry", async () => {
    const { run } = setup();
    await run("task.create", { title: "Original", priority: "high", labels: "ui" }, LEAD);
    const copy = await run("task.duplicate", { id: "task-1" }, LEAD);
    expect(copy).toMatchObject({ id: "task-2", copiedFrom: "task-1", status: "todo", priority: "high" });
    const mine = await run("task.duplicate", { id: "task-1" }, IMPL1);
    expect(mine.note).toContain("not carried over: priority (high)");
    expect(mine.note).toContain("labels");
    const original = await run("task.get", { id: "task-1" }, LEAD);
    // Its log says so — the log is task.history's.
    expect(JSON.stringify(await run("task.history", { id: "task-1" }, LEAD))).toContain("copiedTo");
    // The link, both ways, by key — and no uid: agents address keys only.
    expect(original.task).toMatchObject({ copiedFrom: null, copies: ["task-2", "task-3"] });
    const read = (await run("task.get", { id: "task-2" }, LEAD)).task;
    expect(read).toMatchObject({ copiedFrom: "task-1", copies: [], blockedBy: [], title: "Original" });
    expect(read).not.toHaveProperty("uid");
    // Where the copy went is said as it is: a parked source's copy is parked.
    await run("task.update", { id: "task-1", status: "backlog" }, LEAD);
    const parked = await run("task.duplicate", { id: "task-1" }, LEAD);
    expect(parked.note).toContain("parked in the team's backlog");
    expect(parked.note).not.toContain("pool");
  });

  it("transfers a task to another team by name, the lead's to do, and says to tell them", async () => {
    const { run, refused } = setup();
    await run("task.create", { title: "Hand over", assignee: "impl-1" }, LEAD);
    expect(await refused("task.transfer", { id: "task-1", to: "web" }, IMPL1)).toContain("handing a task to another team is lead's");
    const moved = await run("task.transfer", { id: "task-1", to: "web" }, LEAD);
    expect(moved).toMatchObject({ id: "task-1", team: "web" });
    expect(moved.note).toContain("tell its lead with mail.send");
    // Who held it is named too: it loses the task without a word from the board.
    expect(moved.note).toContain("impl-1, who held it");
    // Off this team's board now: the lead reads only its own.
    expect(await refused("task.get", { id: "task-1" }, LEAD)).toContain("another team's board");
    expect(await refused("task.transfer", { id: "task-1", to: "nowhere" }, LEAD)).toBeTruthy();
  });

  it("refuses a title past its cap in words an agent can act on", async () => {
    const { run, refused } = setup();
    const long = "x".repeat(134);
    const said = "title is 134 characters — at most 120; shorten it by 14";
    expect(await refused("task.create", { title: long }, LEAD)).toBe(said);
    await run("task.create", { title: "Short" }, LEAD);
    expect(await refused("task.update", { id: "task-1", title: long }, LEAD)).toBe(said);
    // Spaces at the ends are never kept, so they never count.
    const padded = `  ${"y".repeat(120)}   `;
    const made = await run("task.create", { title: padded }, LEAD);
    const kept = await run("task.get", { id: stringOf(made.id, "task id") }, LEAD);
    expect(kept.task).toMatchObject({ title: "y".repeat(120) });
  });

  it("creates into the backlog when asked — never issuable there — and refuses any other start", async () => {
    const { run, refused } = setup();
    await run("task.create", { title: "Idea", status: "backlog" }, IMPL1);
    const listed = recordsOf((await run("task.list", { status: "backlog" }, LEAD)).tasks, "tasks");
    expect(listed.map((t) => [stringOf(t.id, "task id"), booleanOf(t.issuable, "issuable")])).toEqual([["task-1", false]]);
    expect(await refused("task.create", { title: "x", status: "done" }, LEAD)).toContain("created in todo or backlog");
    expect(await refused("task.list", { status: "parked" }, LEAD)).toContain("backlog, todo");
  });

  it("an illegal move teaches the ladder: the refusal says where the task can go from here", async () => {
    const { run, refused } = setup();
    await run("task.create", { title: "Already shipped", assignee: "impl-1" }, LEAD);
    expect(await refused("task.update", { id: "task-1", status: "done" }, LEAD)).toBe(
      "a task cannot go from todo to done — from todo it can go to backlog, in-progress, blocked, review, cancelled",
    );
    await run("task.update", { id: "task-1", status: "in-progress" }, IMPL1);
    await run("task.update", { id: "task-1", status: "review" }, IMPL1);
    // Requeueing is the lead's: the worker hears whose move it is.
    expect(await refused("task.update", { id: "task-1", status: "todo" }, IMPL1)).toContain("that move is lead's");
    // Its own task withdrawn from review is the worker's.
    expect((await run("task.update", { id: "task-1", status: "in-progress" }, IMPL1)).status).toBe("in-progress");
    await run("task.update", { id: "task-1", status: "review" }, IMPL1);
    await run("task.update", { id: "task-1", status: "done" }, LEAD);
    expect(await refused("task.update", { id: "task-1", status: "in-progress" }, LEAD)).toBe(
      "a task cannot go from done to in-progress — from done it can go to backlog, todo",
    );
  });

  it("a board is its team's: naming another team, or reading its task, is refused", async () => {
    const { refused, run } = setup();
    expect(await refused("task.list", { team: "web", status: "todo" }, LEAD)).toContain('you stand on "api", not "web"');
    expect(await refused("task.list", { team: "nope", status: "todo" }, LEAD)).toContain('no team "nope"');
    await run("task.create", { title: "web's" }, OTHER_LEAD);
    expect(await refused("task.get", { id: "task-1" }, LEAD)).toContain("another team's board");
    expect(await refused("task.comment", { id: "task-1", body: "hi" }, LEAD)).toContain("another team's board");
    // The same team by name is fine — it is the caller's own.
    expect(await run("task.list", { team: "api", status: "todo" }, LEAD)).toMatchObject({ count: 0 });
  });

  it("list names the statuses it wants — closed work only when named — and rows carry no body or thread", async () => {
    const { run, refused } = setup();
    await run("task.create", { title: "a", assignee: "impl-1", body: "secret brief" }, LEAD);
    await run("task.create", { title: "b" }, LEAD);
    await run("task.create", { title: "c" }, LEAD);
    await run("task.update", { id: "task-1", status: "in-progress" }, IMPL1);
    await run("task.update", { id: "task-3", status: "cancelled" }, LEAD);
    expect(await refused("task.list", {}, LEAD)).toContain('missing required argument "status"');
    expect(await refused("task.list", { status: " , " }, LEAD)).toContain("name the statuses you want");
    expect(await refused("task.list", { status: "todo,later" }, LEAD)).toContain('not "later"');
    const open = await run("task.list", { status: "todo,in-progress" }, LEAD);
    expect(open.count).toBe(2);
    expect(JSON.stringify(open)).not.toContain("secret brief");
    expect(recordsOf(open.tasks, "tasks").map((t) => `${stringOf(t.id, "task id")}:${booleanOf(t.issuable, "issuable")}`)).toEqual(["task-1:false", "task-2:true"]);
    expect((await run("task.list", { status: "cancelled" }, LEAD)).count).toBe(1);
    expect((await run("task.list", { status: "todo,in-progress", assignee: "pool" }, LEAD)).count).toBe(1);
    expect((await run("task.list", { status: "todo,in-progress", assignee: "impl-2" }, LEAD)).count).toBe(0);
    expect((await run("task.list", { status: "todo", priority: "high" }, LEAD)).count).toBe(0);
  });

  it("every row and every task says what it left for another call — counts only", async () => {
    const { run } = setup();
    await run("task.create", { title: "a", assignee: "impl-1" }, LEAD);
    await run("task.comment", { id: "task-1", body: "one" }, IMPL1);
    await run("task.update", { id: "task-1", body: "v2" }, LEAD);
    const [row] = recordsOf((await run("task.list", { status: "todo" }, LEAD)).tasks, "tasks");
    expect(recordOf(row, "row").more).toEqual({ comments: 1, history: 1, briefVersions: 1 });
    const got = recordOf((await run("task.get", { id: "task-1" }, LEAD)).task, "task");
    expect(got.more).toEqual({ comments: 1, history: 1, briefVersions: 1 });
    // The log and earlier briefs are history's, never the task's.
    expect(got).not.toHaveProperty("log");
    expect(got).not.toHaveProperty("briefs");
  });

  it("get carries the task as it stands — a closed one without its thread — with its blockers' statuses and what it unblocks", async () => {
    const { run } = setup();
    await run("task.create", { title: "first", body: "the brief" }, LEAD);
    await run("task.create", { title: "second", blockedBy: "task-1" }, LEAD);
    await run("task.comment", { id: "task-1", body: "on it" }, IMPL1);
    const got = recordOf((await run("task.get", { id: "task-1" }, IMPL1)).task, "task");
    expect(got).toMatchObject({ id: "task-1", body: "the brief", unblocks: ["task-2"], issuable: true });
    expect(got.comments).toEqual([{ n: 1, at: 42, from: "impl-1", body: "on it" }]);
    const second = recordOf((await run("task.get", { id: "task-2" }, IMPL1)).task, "task");
    expect(second).toMatchObject({ blockers: [{ id: "task-1", status: "todo" }], issuable: false });
    // Closed: the thread is history's, counted.
    await run("task.update", { id: "task-1", status: "cancelled" }, LEAD);
    const closed = recordOf((await run("task.get", { id: "task-1" }, IMPL1)).task, "task");
    expect(closed).not.toHaveProperty("comments");
    expect(closed.more).toMatchObject({ comments: 1 });
  });

  it("every answer carries the board's rev, and every answer about one task its more — writes and reads alike", async () => {
    const { run } = setup();
    const shaped = (answer: Record<string, unknown>, aboutOne: boolean) => {
      expect(typeof answer.rev).toBe("number");
      if (aboutOne) expect(answer.more).toMatchObject({ comments: expect.any(Number), history: expect.any(Number), briefVersions: expect.any(Number) });
    };
    shaped(await run("task.create", { title: "a" }, LEAD), true);
    shaped(await run("task.comment", { id: "task-1", body: "x" }, LEAD), true);
    shaped(await run("task.update", { id: "task-1", priority: "high" }, LEAD), true);
    shaped(await run("task.duplicate", { id: "task-1" }, LEAD), true);
    for (const kind of ["log", "comments", "briefs"]) shaped(await run("task.history", { id: "task-1", kind }, LEAD), true);
    shaped(await run("task.transfer", { id: "task-2", to: "web" }, LEAD), true);
    shaped(await run("task.get", { id: "task-1" }, LEAD), false);
    shaped(await run("task.list", { status: "todo" }, LEAD), false);
    shaped(await run("task.search", { query: "a" }, LEAD), false);
    shaped(await run("task.since", { since: "0" }, LEAD), false);
    shaped(await run("task.brief", {}, LEAD), false);
  });

  it("history gives a task's log, comments or earlier briefs, the log filtered by field", async () => {
    const { run, refused } = setup();
    await run("task.create", { title: "a", assignee: "impl-1", body: "first" }, LEAD);
    await run("task.update", { id: "task-1", body: "second", priority: "high" }, LEAD);
    await run("task.comment", { id: "task-1", body: "noted" }, IMPL1);
    const log = recordsOf((await run("task.history", { id: "task-1" }, IMPL1)).log, "log");
    expect(log.map((e) => stringOf(e.field, "log field"))).toEqual(["priority", "body"]);
    expect(listOf((await run("task.history", { id: "task-1", field: "body" }, IMPL1)).log, "log")).toHaveLength(1);
    expect(await run("task.history", { id: "task-1", kind: "briefs" }, IMPL1)).toEqual({
      id: "task-1",
      current: 2,
      briefs: [{ v: 1, body: "first" }],
      more: { comments: 1, history: 2, briefVersions: 1 },
      rev: 3,
    });
    expect(recordsOf((await run("task.history", { id: "task-1", kind: "comments" }, IMPL1)).comments, "comments").map((c) => stringOf(c.body, "comment body"))).toEqual(["noted"]);
    expect(await refused("task.history", { id: "task-1", kind: "everything" }, IMPL1)).toContain("kind must be");
  });

  it("search finds a task by its words, closed work included, within the caller's team and filters", async () => {
    const { run } = setup();
    await run("task.create", { title: "Move the board to SQLite" }, LEAD);
    await run("task.create", { title: "Other" }, LEAD);
    await run("task.comment", { id: "task-2", body: "we chose sqlite for it" }, LEAD);
    await run("task.update", { id: "task-2", status: "cancelled" }, LEAD);
    await run("task.create", { title: "web sqlite work" }, OTHER_LEAD);
    const found = await run("task.search", { query: "sqlite" }, LEAD);
    expect(recordsOf(found.hits, "hits").map((h) => [stringOf(h.id, "hit id"), stringOf(h.matched, "hit field")])).toEqual([
      ["task-1", "brief"],
      ["task-2", "comment 1"],
    ]);
    expect((await run("task.search", { query: "sqlite", status: "todo" }, LEAD)).count).toBe(1);
    // Better matches of another team never crowd the caller's own out.
    for (let i = 0; i < 90; i += 1) await run("task.create", { title: `web zinc ${i}` }, OTHER_LEAD);
    await run("task.create", { title: "our zinc" }, LEAD);
    const ours = await run("task.search", { query: "zinc", limit: 5 }, LEAD);
    expect(recordsOf(ours.hits, "hits").map((h) => stringOf(h.title, "hit title"))).toEqual(["our zinc"]);
  });

  it("since names what changed after a rev — or from a time — and every answer carries the rev to ask next", async () => {
    const { run, refused } = setup();
    await run("task.create", { title: "a" }, LEAD);
    await run("task.create", { title: "b" }, LEAD);
    const { rev } = await run("task.list", { status: "todo" }, LEAD);
    expect(typeof rev).toBe("number");
    await run("task.comment", { id: "task-2", body: "moved on" }, LEAD);
    const since = await run("task.since", { since: String(rev) }, LEAD);
    expect(recordsOf(since.tasks, "tasks").map((t) => stringOf(t.id, "task id"))).toEqual(["task-2"]);
    expect(since.rev).toBe(numberOf(rev, "rev") + 1);
    expect(listOf((await run("task.since", { since: "1970-01-01T00:00:00Z" }, LEAD)).tasks, "tasks")).toHaveLength(2);
    expect(await refused("task.since", { since: "yesterday-ish" }, LEAD)).toContain("neither a rev nor a time");
  });

  it("since says what changed after each mark: the comments gained, the fields moved, a task new since", async () => {
    const { run } = setup();
    await run("task.create", { title: "a" }, LEAD);
    const before = numberOf((await run("task.list", { status: "todo" }, LEAD)).rev, "rev");
    await run("task.comment", { id: "task-1", body: "one" }, LEAD);
    const between = numberOf((await run("task.list", { status: "todo" }, LEAD)).rev, "rev");
    await run("task.comment", { id: "task-1", body: "two" }, LEAD);
    await run("task.update", { id: "task-1", priority: "high" }, LEAD);
    const changed = (mark: number) => run("task.since", { since: String(mark) }, LEAD).then((a) => recordsOf(a.tasks, "tasks")[0]?.changed);
    expect(await changed(before - 1)).toEqual({ new: true, comments: 2, fields: ["priority"] });
    expect(await changed(before)).toEqual({ new: false, comments: 2, fields: ["priority"] });
    expect(await changed(between)).toEqual({ new: false, comments: 1, fields: ["priority"] });
  });

  it("brief is the board at a glance for whoever hands out work — and refuses a working role", async () => {
    const { run, refused } = setup();
    await run("task.create", { title: "a", assignee: "impl-1" }, LEAD);
    await run("task.create", { title: "b", assignee: "impl-2" }, LEAD);
    await run("task.update", { id: "task-2", status: "in-progress" }, IMPL2);
    await run("task.update", { id: "task-2", status: "review" }, IMPL2);
    const brief = await run("task.brief", {}, LEAD);
    expect(brief.board).toEqual({ backlog: 0, todo: 1, "in-progress": 0, blocked: 0, review: 1 });
    expect(recordsOf(brief.waitingOnYou, "waiting tasks").map((t) => stringOf(t.id, "task id"))).toEqual(["task-2"]);
    expect(typeof brief.rev).toBe("number");
    expect(await refused("task.brief", {}, IMPL1)).toContain("for whoever hands out work");
  });

  it("update applies several fields at once and names what changed; ids are checked by shape", async () => {
    const { run, refused } = setup();
    await run("task.create", { title: "a", assignee: "impl-1" }, LEAD);
    const changed = await run(
      "task.update",
      { id: "task-1", assignee: "impl-2", priority: "low", title: "renamed", artifacts: "kd-tasks, kd-tasks-ui" },
      LEAD,
    );
    expect(changed).toEqual({
      id: "task-1",
      changed: ["assignee", "priority", "title", "artifacts"],
      status: "todo",
      assignee: "impl-2",
      priority: "low",
      saved: true,
      more: { comments: 0, history: 4, briefVersions: 0 },
      rev: 2,
    });
    expect((await run("task.update", { id: "task-1", assignee: "pool" }, LEAD)).assignee).toBeNull();
    expect(await refused("task.update", { id: "task-1" }, LEAD)).toContain("nothing to change");
    expect(await refused("task.update", { id: "pane-1", status: "in-progress" }, LEAD)).toContain("not a task id");
    expect(await refused("task.update", { id: "task-9", status: "in-progress" }, LEAD)).toContain("no such task");
    expect(await refused("task.update", { id: "task-1", status: "later" }, LEAD)).toContain("status must be");
    expect(await refused("task.create", { title: "x", priority: "urgent" }, LEAD)).toContain("priority must be");
  });

  it("labels: set at creation and by update, listed on rows, and a list narrows to one", async () => {
    const { run, refused } = setup();
    await run("task.create", { title: "Copy pass", assignee: "impl-1", labels: "Copy Edit, ui" }, LEAD);
    await run("task.create", { title: "Other" }, LEAD);
    const listed = recordsOf((await run("task.list", { status: "todo", label: "copy edit" }, LEAD)).tasks, "tasks");
    expect(listed.map((t) => [t.id, t.labels])).toEqual([["task-1", ["copy-edit", "ui"]]]);
    // The assignee files its own task; the change is named.
    const updated = await run("task.update", { id: "task-1", labels: "ui" }, IMPL1);
    expect(updated.changed).toEqual(["labels"]);
    expect(await refused("task.update", { id: "task-2", labels: "ui" }, IMPL1)).toContain("its labels are");
    expect(await refused("task.update", { id: "task-1", labels: "a/b" }, LEAD)).toContain("is not a label");
  });

  it("refuses labels sent as an array — never drops them — and names a filter that is no label", async () => {
    const { refused } = setup();
    expect(await refused("task.create", { title: "Copy pass", labels: ["ui"] }, LEAD)).toContain('"labels" must be a string');
    expect(await refused("task.list", { status: "todo", label: "--" }, LEAD)).toContain('"--" is not a label');
  });

  it("tells the agent when its change is held but not on disk", async () => {
    const { run, store } = setup();
    const landed = await run("task.create", { title: "a" }, LEAD);
    expect(landed.saved).toBe(true);
    expect(landed.note).not.toContain("NOT saved");
    store.failNextWrite("disk full");
    const held = await run("task.update", { id: "task-1", priority: "high" }, LEAD);
    expect(held.saved).toBe(false);
    expect(held.note).toContain("NOT saved to disk yet (disk full)");
  });

  it("promises no delivery anywhere in what an agent reads", async () => {
    const { registry, run } = setup();
    const words = JSON.stringify(registry.list()) + JSON.stringify(await run("task.create", { title: "x", assignee: "impl-1" }, LEAD));
    for (const promise of ["will reach", "next turn", "turn boundary", "wakes", "delivered to"]) {
      expect(words).not.toContain(promise);
    }
  });
});

describe("task commands — epics", () => {
  async function family() {
    const kit = setup();
    await kit.run("task.create", { title: "Epics", kind: "epic" }, IMPL1);
    await kit.run("task.create", { title: "Schema", parent: "task-1" }, IMPL1);
    await kit.run("task.create", { title: "Rules", parent: "task-1", assignee: "impl-2" }, LEAD);
    await kit.run("task.create", { title: "Loose" }, LEAD);
    return kit;
  }

  it("a member makes an epic and work under it; rows say which is an epic, its progress, and a task's epic", async () => {
    const { run } = await family();
    const listed = recordsOf((await run("task.list", { status: "todo" }, LEAD)).tasks, "tasks");
    expect(listed.map((t) => [t.id, t.kind, t.parent, t.progress])).toEqual([
      ["task-1", "epic", undefined, { done: 0, open: 2, cancelled: 0 }],
      ["task-2", undefined, "task-1", undefined],
      ["task-3", undefined, "task-1", undefined],
      ["task-4", undefined, undefined, undefined],
    ]);
    // A row of work under no epic carries nothing it does not have.
    expect(Object.keys(listed[3])).not.toContain("parent");
    expect(Object.keys(listed[3])).not.toContain("kind");
  });

  it("a list narrows to epics, to one epic's tasks, or to the tasks under none", async () => {
    const { run } = await family();
    const ids = async (args: Record<string, string>) =>
      recordsOf((await run("task.list", { status: "todo", ...args }, LEAD)).tasks, "tasks").map((t) => stringOf(t.id, "task id"));
    expect(await ids({ kind: "epic" })).toEqual(["task-1"]);
    expect(await ids({ parent: "task-1" })).toEqual(["task-2", "task-3"]);
    expect(await ids({ parent: "none" })).toEqual(["task-1", "task-4"]);
  });

  it("get reads an epic with its progress and none of its tasks — those come by status from list; a task with its epic", async () => {
    const { run } = await family();
    const epic = recordOf((await run("task.get", { id: "task-1" }, LEAD)).task, "task");
    expect(epic).toMatchObject({ kind: "epic", parent: null, progress: { done: 0, open: 2, cancelled: 0 } });
    expect(epic).not.toHaveProperty("tasks");
    expect(epic).not.toHaveProperty("moreTasks");
    const todo = recordsOf((await run("task.list", { status: "todo", parent: "task-1" }, LEAD)).tasks, "tasks");
    expect(todo.map((t) => t.id)).toEqual(["task-2", "task-3"]);
    const work = recordOf((await run("task.get", { id: "task-2" }, LEAD)).task, "task");
    expect(work).toMatchObject({ kind: "task", parent: { id: "task-1", title: "Epics" } });
    expect(work).not.toHaveProperty("progress");
  });

  it("list and get count an epic's tasks in every status: done done, every other open status open, cancelled aside", async () => {
    const { run } = setup();
    await run("task.create", { title: "Epic", kind: "epic" }, LEAD);
    const walk = { done: ["in-progress", "review", "done"], "in-progress": ["in-progress"], review: ["in-progress", "review"], blocked: ["blocked"], cancelled: ["cancelled"] };
    for (const steps of Object.values(walk)) {
      const made = await run("task.create", { title: "Step", parent: "task-1", assignee: "lead" }, LEAD);
      for (const status of steps) await run("task.update", { id: stringOf(made.id, "task id"), status }, LEAD);
    }
    const expected = { done: 1, open: 3, cancelled: 1 };
    const rows = recordsOf((await run("task.list", { status: "todo,in-progress,review,blocked,done,cancelled" }, LEAD)).tasks, "tasks");
    expect(rows.find((row) => row.id === "task-1")?.progress).toStrictEqual(expected);
    // Work carries no progress, whatever its status.
    expect(rows.filter((row) => row.id !== "task-1").every((row) => !("progress" in row))).toBe(true);
    expect(recordOf((await run("task.get", { id: "task-1" }, LEAD)).task, "task").progress).toStrictEqual(expected);
  });

  it("update moves a task between epics for whoever hands out work, names it changed, and refuses a working role", async () => {
    const { run, refused } = await family();
    await run("task.create", { title: "Other", kind: "epic" }, LEAD);
    const moved = await run("task.update", { id: "task-4", parent: "task-5" }, LEAD);
    expect(moved.changed).toEqual(["parent"]);
    const out = await run("task.update", { id: "task-2", parent: "none" }, LEAD);
    expect(out.changed).toEqual(["parent"]);
    expect(recordOf((await run("task.get", { id: "task-2" }, LEAD)).task, "task").parent).toBeNull();
    expect(await refused("task.update", { id: "task-3", parent: "none" }, IMPL2)).toContain("parent is lead's to set");
  });

  it("refuses a kind that is no kind, an epic under an epic, and closing an epic with open work — naming it", async () => {
    const { run, refused } = await family();
    expect(await refused("task.create", { title: "x", kind: "story" }, LEAD)).toBe('kind must be task or epic, not "story"');
    // "none" reads as no epic in every command.
    const loose = await run("task.create", { title: "Loose too", parent: "none" }, LEAD);
    expect(recordOf((await run("task.get", { id: stringOf(loose.id, "task id") }, LEAD)).task, "task").parent).toBeNull();
    expect(await refused("task.create", { title: "x", kind: "epic", parent: "task-1" }, LEAD)).toContain("one level");
    expect(await refused("task.update", { id: "task-1", status: "cancelled" }, LEAD)).toBe(
      "this epic still has open work — task-2 (to do), task-3 (to do); close or move them first (task.list parent=<epic> lists them all)",
    );
    await run("task.update", { id: "task-2", status: "cancelled" }, LEAD);
    await run("task.update", { id: "task-3", status: "cancelled" }, LEAD);
    expect((await run("task.update", { id: "task-1", status: "cancelled" }, LEAD)).status).toBe("cancelled");
  });

  it("tells agents the epic rules in the words they read", () => {
    expect(STATUS_ARG).toContain("An epic is done or cancelled only once every task under it is closed");
  });
});
