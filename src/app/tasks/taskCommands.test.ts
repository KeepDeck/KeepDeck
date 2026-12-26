import { describe, expect, it } from "vitest";
import { createCommandRegistry, type CommandArgs, type CommandSource, type RawArgs } from "../../domain/commands";
import type { WriteSource } from "../../domain/lifecycle";
import { configureRoleCatalog, headAddress, teamRoles, type TeamRole } from "../../domain/mail";
import type { Asker } from "../../ipc/generated/shell/Asker";
import type { AgentAnswer } from "../../ipc/generated/tasks/AgentAnswer";
import type { AgentRead } from "../../ipc/generated/tasks/AgentRead";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { Row } from "../../ipc/generated/tasks/Row";
import type { Task } from "../../ipc/generated/tasks/Task";
import type { TaskSearch } from "../../ipc/generated/tasks/TaskSearch";
import { OPEN_STATUSES, TASK_PRIORITIES, TASK_STATUSES } from "../../ipc/generated/tasks/ladder";
import { TASKS_SHUT_WORDS } from "../../presentation/tasks/boardWords";
import { savedOf } from "../../presentation/tasks/agentAnswerView";
import { EPIC_NOTE, BAD_ARGUMENT, copiedNote, handedNote, placedNote } from "../../presentation/tasks/agentWords";
import { notAppliedWords, refusalWords, type AgentReader } from "../../presentation/tasks/refusalWords";
import { registerTaskCommands, type AgentDoors } from "./taskCommands";
import { NO_PANE, from, teamedWorkspaces } from "./testSupport";
import { recordOf } from "../../testing/values.test-support";

// The agents' commands over doubles of the boards' doors: what the page
// does is place the caller, read its arguments, ask the board and lay the
// answer out. What the board decides is its own crate's to test, and the
// whole path the host's transcripts'.

const more = { comments: 0, history: 0, briefVersions: 0 };
const row: Row = {
  id: "task-1",
  title: "One",
  status: "todo",
  priority: "normal",
  assignee: null,
  author: "lead",
  blockedBy: [],
  labels: [],
  issuable: true,
  artifacts: 0,
  updated: 1,
  more,
};
const task: Task = {
  uid: "uid-1",
  id: "task-1",
  teamId: "team-1",
  kind: "task",
  title: "One",
  body: "",
  bodyV: 1,
  briefs: [],
  status: "todo",
  priority: "normal",
  assignee: "impl-1",
  author: "lead",
  artifacts: [],
  labels: [],
  comments: [],
  log: [],
  created: 1,
  updated: 1,
};
const applied = (tasks: Task[] = [task], extra: Partial<Extract<Asked, { kind: "applied" }>> = {}): Asked => ({
  kind: "applied",
  rev: 3,
  storeRev: 9,
  unsaved: null,
  retrying: true,
  tasks: tasks.map((one) => ({ task: one, changed: ["status"], heldBy: "impl-1" })),
  notCarried: [],
  ...extra,
});

interface Calls {
  reads: { source: WriteSource; asker: Asker; roster: string[]; read: AgentRead }[];
  finds: TaskSearch[];
  intents: { source: WriteSource; asker: Asker; roster: string[]; op: Op }[];
}

function setup(answers: { read?: (read: AgentRead) => AgentAnswer | Promise<never>; intent?: (op: Op) => Asked } = {}) {
  const workspaces = teamedWorkspaces();
  const calls: Calls = { reads: [], finds: [], intents: [] };
  const doors: AgentDoors = {
    read: async (source, asker, roster, read) => {
      calls.reads.push({ source, asker, roster, read });
      const answer = await (answers.read ?? (() => ({ kind: "list", tasks: [row] }) as AgentAnswer))(read);
      return { life: 1, version: 4, rev: 7, answer };
    },
    find: async (_source, _asker, _roster, search) => {
      calls.finds.push(search);
      return { life: 1, version: 4, rev: 7, answer: [{ ...row, matched: { kind: "comment", n: 2 }, snippet: "…" }] };
    },
    intent: async (source, asker, roster, op) => {
      calls.intents.push({ source, asker, roster, op });
      return (answers.intent ?? (() => applied()))(op);
    },
  };
  const registry = createCommandRegistry();
  const dispose = registerTaskCommands(registry, { workspaces: () => workspaces, doors });
  const run = async (id: string, args: CommandArgs, source: CommandSource) => {
    const result = await registry.execute(id, args, source);
    if (!result.ok) throw new Error(result.error.message);
    return recordOf(result.value, "command result");
  };
  const refused = async (id: string, args: RawArgs, source: CommandSource) => {
    const result = await registry.execute(id, args, source);
    if (result.ok) throw new Error(`expected a refusal, got ${JSON.stringify(result.value)}`);
    return result.error.message;
  };
  return { registry, calls, run, refused, dispose, workspaces };
}

/** The lead of team-1, whose board it runs, as its refusals are worded. */
const TO_LEAD: AgentReader = { kind: "agent", address: "lead", runners: ["lead"], open: OPEN_STATUSES, creating: false };

const LEAD = from("pane-1");
const IMPL1 = from("pane-2");
/** The lead of ws-1's root team. */
const ROOT_LEAD = from("pane-7");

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

  it("asks nothing for a caller it cannot place, nor for a call it cannot read", async () => {
    const { refused, calls } = setup();
    expect(await refused("task.create", { title: "x" }, NO_PANE)).toContain("not attached to one");
    // No tool takes a team: a call is about the caller's own board.
    for (const id of ["task.create", "task.list", "task.search", "task.since", "task.brief"]) expect(await refused(id, { team: "web" }, LEAD), id).toContain('unknown argument "team"');
    expect(await refused("task.get", { id: "one" }, LEAD)).toContain("is not a task id");
    expect(await refused("task.since", { since: "yesterday" }, LEAD)).toContain("neither a rev nor a time");
    expect(await refused("task.update", { id: "task-1" }, LEAD)).toContain("nothing to change");
    expect(await refused("task.transfer", { id: "task-1", to: "nobody" }, LEAD)).toContain('no team "nobody"');
    expect(calls).toEqual({ reads: [], finds: [], intents: [] });
  });

  it("asks as the caller its pane is: its workspace, team and pane, its seat, and its team's roster", async () => {
    const { run, calls } = setup();
    await run("task.comment", { id: "task-1", body: "hi" }, IMPL1);
    expect(calls.intents[0]).toMatchObject({
      source: { workspace: "ws-1", team: "team-1", pane: "pane-2" },
      asker: { kind: "agent", seat: { address: "impl-1", roleId: null }, teamId: "team-1" },
      roster: ["lead", "impl-1", "impl-2"],
      op: { kind: "change", id: "task-1", changes: [{ kind: "comment", body: "hi" }] },
    });
    await run("task.list", { status: "todo", assignee: "impl-9" }, IMPL1);
    expect(calls.reads[0]).toMatchObject({ source: { pane: "pane-2" }, roster: ["lead", "impl-1", "impl-2"] });
  });
});

describe("the writes", () => {
  it("make a task as the call names it, a fresh uid each, and answer with the store's rev", async () => {
    const { run, calls } = setup();
    const answer = await run(
      "task.create",
      { title: " Ship it ", assignee: "impl-1", priority: "high", blockedBy: "task-2, task-3", labels: "docs", status: "backlog", kind: "epic", parent: "none" },
      LEAD,
    );
    // No team named: the board makes it on the caller's own.
    expect(calls.intents[0]?.op).toEqual({
      kind: "create",
      task: { title: "Ship it", assignee: "impl-1", priority: "high", blockedBy: ["task-2", "task-3"], labels: ["docs"], status: "backlog", kind: "epic" },
      uid: expect.any(String),
    });
    expect(answer).toMatchObject({ id: "task-1", saved: true, rev: 9, note: placedNote(task, "lead") + EPIC_NOTE.created("epic") });
    await run("task.create", { title: "Again" }, LEAD);
    // One on the root team asks as well: whether it may is the board's to say.
    await run("task.create", { title: "Mine" }, ROOT_LEAD);
    expect(calls.intents[2]?.op).toMatchObject({ kind: "create", task: { title: "Mine" } });
    const [first, again] = calls.intents.map(({ op }) => (op.kind === "create" ? op.uid : null));
    expect(again).not.toBe(first);
    // From an agent that sends every argument: a kind left blank asks for none.
    await run("task.create", { title: "Blank", kind: " " }, LEAD);
    expect(calls.intents[3]?.op).toMatchObject({ kind: "create", task: { title: "Blank", kind: undefined } });
    await expect(run("task.list", { status: "todo", kind: "" }, LEAD)).rejects.toThrow("kind must be");
  });

  it("copy a task, say what it left behind, and hand one over by the target's name", async () => {
    const left = [{ field: "priority", was: "high" }] as const;
    const { run, calls } = setup({ intent: (op) => (op.kind === "duplicate" ? applied([task], { notCarried: [...left] }) : applied()) });
    const copied = await run("task.duplicate", { id: "task-1" }, LEAD);
    expect(calls.intents[0]?.op).toEqual({ kind: "duplicate", id: "task-1", uid: expect.any(String) });
    expect(copied).toMatchObject({ copiedFrom: "task-1", rev: 9, note: copiedNote("task-1", false, left) });
    const handed = await run("task.transfer", { id: "task-1", to: "web" }, LEAD);
    expect(calls.intents[1]?.op).toEqual({ kind: "transfer", id: "task-1", teams: { from: { id: "team-1", name: "api" }, to: { id: "team-2", name: "web" } } });
    // Who runs the receiving team's board, read off that team's seats, at
    // the address the mail's grammar shows it by: the team's id.
    expect(handed).toMatchObject({ team: "web", note: handedNote("web", "task-1", "impl-1", ["lead@team-2"]) });
  });

  it("name who runs the receiving team's board off that team's own seats, not the sender's", async () => {
    // web's head holds a role of the user's own that runs nothing; the
    // sender's own head runs its board. The note is web's.
    const shipped = teamRoles();
    const head = headAddress();
    const boss: TeamRole = { id: "boss", pseudonym: head, label: "Boss", summary: "heads it", charter: ["You HEAD it."], repeatable: false, standing: "leads", grants: [] };
    configureRoleCatalog([...shipped, boss], head);
    try {
      const { run, workspaces } = setup({ intent: () => applied() });
      const [ws] = workspaces;
      workspaces[0] = { ...ws, panes: ws.panes.map((one) => (one.id === "pane-5" ? { ...one, team: { ...one.team, roleId: "boss" } } : one)) };
      const handed = await run("task.transfer", { id: "task-1", to: "web" }, LEAD);
      expect(handed).toMatchObject({ note: handedNote("web", "task-1", "impl-1", []) });
    } finally {
      configureRoleCatalog(shipped, head);
    }
  });

  it("change a task as the call names each field, and name what the board says changed", async () => {
    const { run, calls } = setup();
    const answer = await run(
      "task.update",
      { id: "task-1", status: "done", parent: "task-6", labels: "", assignee: "pool", priority: "low", title: "T", body: "B", blockedBy: "task-2", artifacts: "a" },
      LEAD,
    );
    expect(calls.intents[0]?.op).toEqual({
      kind: "change",
      id: "task-1",
      changes: [
        { kind: "assign", assignee: null },
        { kind: "priority", to: "low" },
        { kind: "title", to: "T" },
        { kind: "body", to: "B" },
        { kind: "blockedBy", to: ["task-2"] },
        { kind: "artifacts", to: ["a"] },
        { kind: "labels", to: [] },
        { kind: "parent", to: "task-6" },
        { kind: "status", to: "done" },
      ],
    });
    expect(answer).toMatchObject({ changed: ["status"], rev: 9 });
  });

  it("read pool and none as nobody and no parent, and a blank so in a new task alone", async () => {
    const { run, refused, calls } = setup();
    for (const none of ["pool", "none", "", " "]) {
      calls.intents.length = 0;
      await run("task.create", { title: "x", assignee: none, parent: none }, LEAD);
      const [made] = calls.intents.map(({ op }) => op);
      expect(made).toMatchObject({ kind: "create", task: { assignee: null } });
      expect(made).not.toMatchObject({ task: { parent: expect.anything() } });
    }
    for (const none of ["pool", "none"]) {
      calls.intents.length = 0;
      await run("task.update", { id: "task-1", assignee: none, parent: none }, LEAD);
      expect(calls.intents[0]?.op).toMatchObject({ changes: [{ kind: "assign", assignee: null }, { kind: "parent", to: null }] });
    }
    // Sent with a change that is meant, the whole call is refused.
    calls.intents.length = 0;
    for (const blank of ["", " "]) {
      expect(await refused("task.update", { id: "task-1", title: "T", assignee: blank }, LEAD)).toBe('assignee is empty — name a role, or "pool" to unassign');
      expect(await refused("task.update", { id: "task-1", title: "T", parent: blank }, LEAD)).toBe('parent is empty — name a task, or "none" to take this one out from under its parent');
      expect(await refused("task.update", { id: "task-1", title: "T", body: blank }, LEAD)).toBe("body is empty — give the new brief whole, or leave the argument out to keep the one it has");
    }
    expect(calls.intents).toEqual([]);
  });

  it("refuse a blank status or priority, which names none", async () => {
    const { run, refused, calls } = setup();
    expect(await refused("task.update", { id: "task-1", title: "T", status: "" }, LEAD)).toBe(BAD_ARGUMENT.notOneOf("status", TASK_STATUSES, ""));
    for (const [id, args] of [["task.update", { id: "task-1", title: "T" }], ["task.create", { title: "T" }], ["task.list", { status: "todo" }]] as const) {
      expect(await refused(id, { ...args, priority: " " }, LEAD), id).toBe(BAD_ARGUMENT.notOneOf("priority", TASK_PRIORITIES, ""));
    }
    expect(await refused("task.search", { query: "x", status: "" }, LEAD)).toContain("name the statuses you want");
    expect(calls.intents).toEqual([]);
    // Which statuses a task may be made in is the board's to say, of a blank too.
    await run("task.create", { title: "T", status: "" }, LEAD);
    expect(calls.intents[0]?.op).toMatchObject({ task: { status: "" } });
  });

  it("take a comment with the move in one ask, and answer its number", async () => {
    const { run, calls } = setup();
    const answer = await run("task.update", { id: "task-1", status: "review", comment: "Ready." }, IMPL1);
    expect(calls.intents.map(({ op }) => op)).toEqual([
      { kind: "change", id: "task-1", changes: [{ kind: "comment", body: "Ready." }, { kind: "status", to: "review" }] },
    ]);
    expect(answer).toHaveProperty("comment");
    // A blank one is asked too: the board says it is blank.
    await run("task.update", { id: "task-1", comment: "" }, IMPL1);
    expect(calls.intents[1]?.op).toMatchObject({ changes: [{ kind: "comment", body: "" }] });
  });

  it("say why an intent was not applied, in the board's words", async () => {
    const refusal = { kind: "blank", field: "title" } as const;
    expect(await setup({ intent: () => ({ kind: "refused", refusal }) }).refused("task.create", { title: "x" }, LEAD)).toBe(refusalWords(refusal, { ...TO_LEAD, creating: true }));
    expect(await setup({ intent: () => ({ kind: "unanswered" }) }).refused("task.comment", { id: "task-1", body: "x" }, LEAD)).toBe(
      notAppliedWords({ kind: "unanswered" }, TO_LEAD),
    );
  });

  it("say a write not saved yet, and whether the board goes on trying", async () => {
    for (const retrying of [true, false]) {
      const unsaved = { code: "busy" } as const;
      const answer = await setup({ intent: () => applied([task], { unsaved, retrying }) }).run("task.comment", { id: "task-1", body: "x" }, LEAD);
      expect(answer).toMatchObject({ saved: false, note: savedOf(unsaved, retrying).unsaved.trim() });
    }
  });
});

describe("a refusal for a power the caller lacks", () => {
  it("names who on its team runs the board, and tells an edit from a new task", async () => {
    const refusal = { kind: "not-yours-to-assign", field: "assignee" } as const;
    const { refused } = setup({ intent: () => ({ kind: "refused", refusal }) });
    const reader: AgentReader = { ...TO_LEAD, address: "impl-1" };
    expect(await refused("task.update", { id: "task-1", assignee: "lead" }, IMPL1)).toBe(refusalWords(refusal, reader));
    expect(await refused("task.create", { title: "x", assignee: "lead" }, IMPL1)).toBe(refusalWords(refusal, { ...reader, creating: true }));
  });
});

describe("the reads", () => {
  it("list the statuses named, held to the call's filters as the board takes them", async () => {
    const { run, calls } = setup();
    const answer = await run("task.list", { status: "todo,review", assignee: "pool", priority: "high", label: "Docs", kind: "task", parent: "none" }, LEAD);
    expect(calls.reads[0]?.read).toEqual({
      kind: "list",
      filters: { statuses: ["todo", "review"], assignee: { kind: "pool" }, priority: "high", label: "Docs", kind: "task", parent: { kind: "no-epic" } },
    });
    expect(answer).toMatchObject({ count: 1, rev: 7 });
    await run("task.list", { status: "done", assignee: "impl-1", parent: "task-6" }, LEAD);
    expect(calls.reads[1]?.read).toMatchObject({ filters: { assignee: { kind: "role", value: "impl-1" }, parent: { kind: "epic", value: "task-6" } } });
  });

  it("search by the words given, twenty at most unless told, any status unless named", async () => {
    const { run, calls } = setup();
    const answer = await run("task.search", { query: "quartz" }, LEAD);
    expect(calls.finds[0]).toMatchObject({ query: "quartz", limit: 20, filters: { statuses: null } });
    expect(answer).toMatchObject({ count: 1, rev: 7 });
    await run("task.search", { query: "quartz", limit: 3, status: "done" }, LEAD);
    expect(calls.finds[1]).toMatchObject({ limit: 3, filters: { statuses: ["done"] } });
  });

  it("read a task, its past one kind at a time, what changed since a mark, and the brief", async () => {
    const { run, calls } = setup({ read: (read) => ({ kind: "since", tasks: [] }) as AgentAnswer & { kind: typeof read.kind } });
    await run("task.since", { since: "12" }, LEAD);
    await run("task.since", { since: "2026-10-06T10:00:00Z" }, LEAD);
    expect(calls.reads.map((one) => one.read)).toEqual([
      { kind: "since", mark: { kind: "rev", value: 12 } },
      { kind: "since", mark: { kind: "at", value: Date.parse("2026-10-06T10:00:00Z") } },
    ]);
    const past = setup({ read: () => ({ kind: "history", past: { kind: "log", id: "task-1", log: [], more } }) });
    expect(await past.run("task.history", { id: "task-1", field: "status" }, LEAD)).toEqual({ id: "task-1", log: [], more, rev: 7 });
    await past.run("task.history", { id: "task-1", kind: "comments" }, LEAD);
    await past.run("task.history", { id: "task-1", kind: "comments", after: 3 }, LEAD);
    expect(past.calls.reads.map((one) => one.read)).toEqual([
      { kind: "history", id: "task-1", past: { kind: "log", field: "status" } },
      { kind: "history", id: "task-1", past: { kind: "comments", after: null } },
      { kind: "history", id: "task-1", past: { kind: "comments", after: 3 } },
    ]);
    for (const kind of ["log", "briefs"]) expect(await past.refused("task.history", { id: "task-1", kind, after: 3 }, LEAD)).toBe(BAD_ARGUMENT.ofAnotherPast("after", "comments", kind));
    for (const kind of ["comments", "briefs"]) expect(await past.refused("task.history", { id: "task-1", kind, field: "status" }, LEAD)).toBe(BAD_ARGUMENT.ofAnotherPast("field", "log", kind));
    for (const after of [-1, 1.5]) expect(await past.refused("task.history", { id: "task-1", kind: "comments", after }, LEAD)).toBe(BAD_ARGUMENT.notACommentNumber(after));
    expect(past.calls.reads).toHaveLength(3);
    const brief = setup({ read: () => ({ kind: "brief", brief: { board: { todo: 1 }, waitingOnYou: [row], labels: [] } }) });
    expect(await brief.run("task.brief", {}, LEAD)).toMatchObject({ board: { todo: 1 }, rev: 7 });
  });

  it("say why a read was not answered, in the board's words", async () => {
    const off = setup({ read: () => Promise.reject({ kind: "board", refusal: { kind: "off" } }) });
    expect(await off.refused("task.list", { status: "todo" }, LEAD)).toBe(TASKS_SHUT_WORDS);
    const unknown = setup({ read: () => Promise.reject({ kind: "read", refusal: { kind: "unknown-task", id: "task-99" } }) });
    expect(await unknown.refused("task.get", { id: "task-99" }, LEAD)).toBe("no such task: task-99");
  });
});
