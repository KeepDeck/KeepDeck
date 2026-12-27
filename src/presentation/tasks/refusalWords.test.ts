import { describe, expect, it } from "vitest";
import type { AskedAct } from "../../ipc/generated/tasks/AskedAct";
import type { BoardRefusal } from "../../ipc/generated/tasks/BoardRefusal";
import type { ReadRefusal } from "../../ipc/generated/tasks/ReadRefusal";
import type { Refusal } from "../../ipc/generated/tasks/Refusal";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import { TASKS_SHUT_WORDS } from "./boardWords";
import { ADVICE, PERSON, notAppliedWords, notReadWords, refusalWords, type AgentReader } from "./refusalWords";

/** impl-1 of a team whose board lead runs. */
const AGENT: AgentReader = { kind: "agent", address: "impl-1", runners: ["lead"], open: ["todo", "review"], creating: false };

type OfKind<R extends { kind: string }> = { [K in R["kind"]]: Extract<R, { kind: K }> };

// One of every kind: a kind the board adds is given here before it compiles.
const RULES: OfKind<TaskRefusal> = {
  "no-team-named": { kind: "no-team-named" },
  "team-required": { kind: "team-required" },
  "assignment-changed": { kind: "assignment-changed", teamId: "team-2", assignmentV: 4 },
  "parent-changed": { kind: "parent-changed" },
  "blockers-changed": { kind: "blockers-changed" },
  "version-required": { kind: "version-required" },
  "transfer-replaced": { kind: "transfer-replaced" },
  "not-on-team": { kind: "not-on-team" },
  "not-your-task": { kind: "not-your-task", assignee: null },
  "not-yours-to-assign": { kind: "not-yours-to-assign", field: "priority" },
  "not-yours-to-move": { kind: "not-yours-to-move" },
  "illegal-transition": { kind: "illegal-transition", from: "in-progress", to: "done", reachable: ["todo", "review"] },
  "blocked-by-open": { kind: "blocked-by-open", blockers: ["task-2"] },
  "parent-waits": { kind: "parent-waits", id: "task-6", blockers: ["task-2"], own: [] },
  "already-claimed": { kind: "already-claimed", assignee: "impl-1" },
  "claim-needs-an-agent": { kind: "claim-needs-an-agent" },
  "assignee-not-on-team": { kind: "assignee-not-on-team", assignee: "impl-9" },
  "unknown-blocker": { kind: "unknown-blocker", ids: ["task-9"] },
  "cross-team-blocker": { kind: "cross-team-blocker", ids: ["task-9"] },
  "self-blocker": { kind: "self-blocker" },
  "subtask-blocker": { kind: "subtask-blocker", ids: ["task-2"] },
  "cyclic-blocker": { kind: "cyclic-blocker", ids: ["task-2"] },
  "unknown-epic": { kind: "unknown-epic", id: "task-9" },
  "cross-team-epic": { kind: "cross-team-epic", id: "task-6" },
  "closed-epic": { kind: "closed-epic", id: "task-6" },
  "epic-within-task": { kind: "epic-within-task", id: "task-6", task: "task-4" },
  "epic-waits-on-task": { kind: "epic-waits-on-task", id: "task-6", task: "task-4", waits: "task-6", blockers: ["task-4"] },
  "cyclic-epic": { kind: "cyclic-epic", id: "task-6", ids: ["task-4"] },
  "epic-has-open-work": { kind: "epic-has-open-work", id: "task-6", open: [{ id: "task-1", status: "todo" }] },
  "epic-has-work-under-way": { kind: "epic-has-work-under-way", id: "task-6", work: [{ id: "task-1", status: "in-progress" }] },
  "bad-create-kind": { kind: "bad-create-kind", value: "story", allowed: ["task", "epic"] },
  "field-cap": { kind: "field-cap", field: "title", max: 120, length: 121 },
  "transfer-closed": { kind: "transfer-closed", status: "cancelled" },
  "transfer-same-team": { kind: "transfer-same-team" },
  "not-yours-to-transfer": { kind: "not-yours-to-transfer" },
  "transfer-linked": { kind: "transfer-linked", blockers: [{ member: null, other: "task-2" }], dependants: [{ member: "task-4", other: "task-3" }] },
  "bad-create-status": { kind: "bad-create-status", status: "in-progress", allowed: ["todo", "backlog"] },
  "bad-label": { kind: "bad-label", label: "a/b", max: 24 },
  "too-many-labels": { kind: "too-many-labels", max: 5 },
  "not-yours-to-label": { kind: "not-yours-to-label", assignee: null },
  blank: { kind: "blank", field: "title" },
  "counter-exhausted": { kind: "counter-exhausted" },
};

const BOARDS: OfKind<BoardRefusal> = {
  "unknown-task": { kind: "unknown-task", id: "task-9" },
  "unknown-team": { kind: "unknown-team", team: "web" },
  "read-only": { kind: "read-only", condition: "damaged" },
  unreadable: { kind: "unreadable", fault: { kind: "failed", cause: { code: "busy" } } },
  loading: { kind: "loading" },
  closing: { kind: "closing" },
  forgotten: { kind: "forgotten" },
};

const EVERY = [...Object.values(RULES), ...Object.values(BOARDS)];

describe("a refusal, said to its reader", () => {
  it("keeps assignment versions out of recovery instructions for older clients", () => {
    for (const refusal of Object.values(RULES)) {
      expect(refusalWords(refusal, AGENT)).not.toMatch(/assignmentV/i);
    }
    expect(refusalWords(RULES["assignment-changed"], AGENT)).toContain("team-2");
  });

  it("names a person no tool and no status by its code, and begins their line with a capital", () => {
    for (const refusal of EVERY) {
      const said = refusalWords(refusal, PERSON);
      expect(said, refusal.kind).not.toMatch(/\btask\.\w|\btodo\b|\bin-progress\b/);
      expect(said, refusal.kind).toMatch(/^(\p{Lu}|"|task-\d)/u);
    }
  });

  it("is one phrase for both: only its letter, its statuses and where to look differ", () => {
    const both = (refusal: TaskRefusal) => [refusalWords(refusal, AGENT), refusalWords(refusal, PERSON)];
    expect(both(RULES["illegal-transition"])).toEqual([
      "a task cannot go from in-progress to done — from in-progress it can go to todo, review",
      "A task cannot go from In progress to Done — from In progress it can go to To do, Review",
    ]);
    expect(both(RULES["epic-has-open-work"])).toEqual([
      "this task still has open work under it — task-1 (todo); close or move it first (task.list status=todo,review scope=project parent=task-6 lists them all)",
      "This task still has open work under it — task-1 (to do); close or move it first",
    ]);
    const two: TaskRefusal = { kind: "epic-has-open-work", id: "task-6", open: [{ id: "task-1", status: "todo" }, { id: "task-2", status: "review" }] };
    expect(refusalWords(two, PERSON)).toBe("This task still has open work under it — task-1 (to do), task-2 (review); close or move them first");
    expect(both(RULES["epic-has-work-under-way"])).toEqual([
      "work under task-6 is under way: task-1 (in-progress); finish it or send it back first",
      "Work under task-6 is under way: task-1 (in progress); finish it or send it back first",
    ]);
    expect(both(RULES["bad-create-status"])[1]).toBe('A task is created in To do or Backlog, not "In progress"');
  });

  it("names a person the brief as the screen does, and an agent the field it sent", () => {
    const refusal = { kind: "field-cap", field: "body", max: 8, length: 9 } as const;
    expect(refusalWords(refusal, PERSON)).toBe("Brief is 9 characters — at most 8; shorten it by 1");
    expect(refusalWords(refusal, AGENT)).toBe("body is 9 characters — at most 8; shorten it by 1");
  });

  it("names the two tasks that clash, and what may be done", () => {
    expect(refusalWords(RULES["cyclic-epic"], PERSON)).toBe(
      "task-4 comes after task-6, and task-6 closes only after the tasks under it — that would be a cycle; pick another parent, or take task-4 off if it is a blocker",
    );
    expect(refusalWords({ kind: "cyclic-epic", id: "task-6", ids: ["task-4", "task-5"] }, PERSON)).toMatch(/^task-4, task-5 come after task-6, .* or take them off if they are blockers$/);
    // One picked as both for a task being made.
    expect(refusalWords({ kind: "cyclic-epic", id: "task-6", ids: ["task-4", "task-6"] }, PERSON)).toBe("task-6 cannot be both the parent and a blocker — a task cannot wait on its own parent");
  });

  it("says which task is under which, and never that one waits where none does", () => {
    expect(refusalWords(RULES["epic-within-task"], PERSON)).toBe("task-6 is under task-4, so it cannot be its parent");
    expect(refusalWords({ kind: "epic-within-task", id: "task-4", task: "task-4" }, PERSON)).toBe("A task cannot go under itself");
    expect(refusalWords(RULES["subtask-blocker"], PERSON)).toBe("task-2 is under this task, which closes only after all under it — a task cannot wait on its own subtask");
    expect(refusalWords({ kind: "subtask-blocker", ids: ["task-2", "task-3"] }, PERSON)).toContain("task-2, task-3 are under this task");
  });

  it("names the parent that waits on the task put under it, or on what comes after it, and the way out", () => {
    const waits = (task: string, ...blockers: string[]) => refusalWords({ kind: "epic-waits-on-task", id: "task-6", task, waits: "task-1", blockers }, PERSON);
    expect(waits("task-4", "task-4")).toBe("task-4 is among the blockers of task-1 — a task cannot have its own subtask as a blocker; take it off there first");
    expect(waits("task-4", "task-5")).toBe("task-5 is among the blockers of task-1 — a task cannot have as a blocker its own subtask, or what is under one or comes after it; take it off there first");
    expect(waits("task-4", "task-5", "task-7")).toMatch(/^task-5, task-7 are among .*; take them off there first$/);
  });

  it("names the parent that waits and what it waits on, or that it is only blocked", () => {
    const waits = (...blockers: string[]) => refusalWords({ kind: "parent-waits", id: "task-6", blockers, own: [] }, PERSON);
    expect(waits("task-2")).toBe("The parent task-6 waits on task-2, so nothing under it starts");
    expect(waits("task-2", "task-3")).toBe("The parent task-6 waits on task-2, task-3, so nothing under it starts");
    expect(waits()).toBe("The parent task-6 is blocked, so nothing under it starts; unblock it");
  });

  it("tells an agent held by a parent where the wait belongs if its own work needs none, and who can move it", () => {
    const waits = (reader: Partial<typeof AGENT>, ...blockers: string[]) => refusalWords({ kind: "parent-waits", id: "task-6", blockers, own: [] }, { ...AGENT, ...reader });
    const held = "the parent task-6 waits on task-2, so nothing under it starts; if this task can go on without task-2, ";
    expect(waits({}, "task-2")).toBe(`${held}ask lead to move that blocker from task-6 to the subtasks that need it`);
    expect(waits({ address: "lead" }, "task-2")).toBe(`${held}move that blocker from task-6 to the subtasks that need it`);
    expect(waits({ runners: [] }, "task-2")).toBe(`${held}tell your user to move that blocker from task-6 to the subtasks that need it`);
    expect(waits({ address: "lead" }, "task-2", "task-3")).toMatch(/without task-2, task-3, move those blockers from task-6 to the subtasks that need them$/);
    const blocked = [{}, { address: "lead" }, { runners: [] }].map((reader) => waits(reader).split("; ")[1]);
    expect(blocked).toEqual(["ask lead to unblock it", "unblock it", "tell your user to unblock it"]);
  });

  it("explains the planning restriction to members and directs only managers to take work without a team", () => {
    const member = refusalWords(RULES["team-required"], AGENT);
    expect(member).toContain("only board managers can plan open tasks without a team");
    expect(member).toContain("edits and comments");
    expect(member).toContain("ask lead");
    expect(member).not.toContain("task.transfer");
    const manager = { ...AGENT, address: "lead" };
    const take = refusalWords(RULES["team-required"], manager);
    expect(take).toContain("task.transfer");
    expect(take).toContain("own team ID");
    expect(refusalWords(RULES["not-on-team"], manager)).not.toContain("task.transfer");
    expect(refusalWords(RULES["transfer-closed"], manager)).toContain("their own team only");
  });

  it("sends one whose parent is closed to whoever may reopen it on their team", () => {
    const told = (reader: Partial<typeof AGENT>) => refusalWords(RULES["closed-epic"], { ...AGENT, ...reader });
    expect([{}, { address: "lead" }, { runners: [] }].map(told)).toEqual(["ask lead to ", "", "tell your user to "].map((who) => `task-6 is closed. If it belongs to your team, ${who}reopen it first`));
  });

  it("sends an agent with a parent the board has not to a search, and to no list of everything", () => {
    expect(refusalWords(RULES["unknown-epic"], AGENT)).toBe("no task-9 in this project. Use task.search to find a task by its words");
    expect(refusalWords(RULES["unknown-epic"], PERSON)).toBe("No task-9 in this project");
    expect(refusalWords(RULES["bad-create-kind"], AGENT)).toBe('kind is task or epic, not "story" — every task is made alike; leave it out');
  });

  it("sends one whose parent waits on its own subtasks to the links to take off", () => {
    const waits = (...own: string[]) => refusalWords({ kind: "parent-waits", id: "task-6", blockers: ["task-2", "task-3", "task-4"], own }, PERSON);
    expect(waits("task-3")).toBe("The parent task-6 waits on its own subtask task-3 — take task-3 off what task-6 waits on");
    expect(waits("task-2", "task-3")).toBe("The parent task-6 waits on its own subtasks task-2, task-3 — take task-2, task-3 off what task-6 waits on");
    // Only whoever runs the board may: another agent asks them.
    const told = (reader: Partial<typeof AGENT>) => refusalWords({ kind: "parent-waits", id: "task-6", blockers: ["task-3"], own: ["task-3"] }, { ...AGENT, ...reader }).split(" — ")[1];
    expect([{}, { address: "lead" }, { runners: [] }].map(told)).toEqual(["ask lead to ", "", "tell your user to "].map((who) => `${who}take task-3 off what task-6 waits on`));
  });

  it("names an agent whoever holds a power it lacks, by address — and with nobody, sends it to its user", () => {
    const lacks: Refusal[] = [
      { kind: "not-your-task", assignee: "impl-2" },
      RULES["not-yours-to-assign"],
      RULES["not-yours-to-move"],
      RULES["not-yours-to-transfer"],
    ];
    const label: Refusal[] = [RULES["not-your-task"], RULES["not-yours-to-label"], { kind: "not-yours-to-label", assignee: "impl-2" }];
    const two = { ...AGENT, runners: ["lead", "pm-1"] };
    for (const refusal of [...lacks, ...label]) {
      expect(refusalWords(refusal, two), refusal.kind).toContain("lead or pm-1");
      expect(refusalWords(refusal, PERSON), refusal.kind).toContain("whoever manages this team's tasks");
    }
    for (const refusal of lacks) {
      expect(refusalWords(refusal, { ...AGENT, runners: [] }), refusal.kind).toContain("nobody manages tasks on this team right now. Tell your user");
    }
    expect(notReadWords({ kind: "read", refusal: { kind: "manages-no-board" } }, two)).toContain("task.brief is for lead or pm-1");
  });

  it("sends whoever may not set a field on: from an edit to those who may, from a new task to one it may make", () => {
    const refusal = { kind: "not-yours-to-assign", field: "priority" } as const;
    expect(refusalWords(refusal, AGENT)).toBe("priority is set by lead — ask them with mail.send, or say it in task.comment");
    expect(refusalWords(refusal, { ...AGENT, creating: true })).toBe("priority is set by lead — you may create a task for yourself or the pool, at normal priority; for anything else ask them");
    expect(refusalWords(refusal, PERSON)).toBe("Priority is set by whoever manages this team's tasks");
  });

  it("advises only whole calls: every status, id and address filled in", () => {
    const said: Record<keyof typeof ADVICE, string> = {
      "epic-has-open-work": refusalWords(RULES["epic-has-open-work"], AGENT),
      "manages-no-board": notReadWords({ kind: "read", refusal: { kind: "manages-no-board" } }, AGENT),
    };
    expect(said["epic-has-open-work"]).toContain("(task.list status=todo,review scope=project parent=task-6 lists them all)");
    expect(said["manages-no-board"]).toBe("task.brief is for lead — your own tasks: task.list status=todo,review assignee=impl-1");
  });

  it("begins an act's other ends as its reader meets them", () => {
    expect(notAppliedWords({ kind: "not-sent" }, PERSON)).toBe("The board did not get this — nothing was done; try again");
    expect(notAppliedWords({ kind: "not-sent" }, AGENT)).toBe("the board did not get this — nothing was done; try again");
  });

  it("say what was withdrawn after it was taken, and why", () => {
    const said: Record<AskedAct["kind"], [AskedAct, string]> = {
      move: [{ kind: "move", to: "done" }, "The move to Done"],
      edit: [{ kind: "edit" }, "The change"],
      create: [{ kind: "create" }, "The new task"],
      duplicate: [{ kind: "duplicate" }, "The copy"],
      transfer: [{ kind: "transfer" }, "The team change"],
    };
    for (const [asked, what] of Object.values(said)) {
      expect(notAppliedWords({ kind: "withdrawn", asked, refusal: { kind: "unknown-task", id: "task-9" } }, PERSON)).toBe(`${what} was withdrawn — no such task: task-9`);
    }
  });
});

describe("a read's refusal, in words", () => {
  const toAgent = (refusal: ReadRefusal) => notReadWords({ kind: "read", refusal }, AGENT);

  it("says each of a read's own refusals in words the asker can act on", () => {
    expect(toAgent({ kind: "unknown-task", id: "task-9" })).toBe("no such task: task-9");
    expect(toAgent({ kind: "unknown-role", role: "impl-9" })).toBe('no "impl-9" on this team. Use a role address from your team');
    expect(toAgent({ kind: "not-a-label", label: "a/b" })).toBe('"a/b" is not a label');
    expect(toAgent({ kind: "unknown-field", field: "bogus" })).toBe('"bogus" is not a field a task\'s log records — status, assignee, body, …');
    expect(toAgent({ kind: "mark-ahead", mark: 99, count: 11 })).toBe("rev 99 is past the board, which stands at 11 — read it again and take the rev its answer gives");
    expect(toAgent({ kind: "cursor-mismatch" })).toContain("task.list again with the same scope");
    expect(toAgent({ kind: "manages-no-board" })).toContain("task.brief is for lead");
  });

  it("says a read the board's rules refused in the rule's words, and the board's and the store's in theirs", () => {
    expect(toAgent({ kind: "task", refusal: { kind: "no-team-named" } })).toBe("this action needs a team. Check the task assignment");
    expect(toAgent({ kind: "task", refusal: { kind: "not-on-team" } })).toBe("this task is outside your team. Check the current assignment");
    expect(notReadWords({ kind: "board", refusal: { kind: "off" } }, AGENT)).toBe(TASKS_SHUT_WORDS);
    expect(notReadWords({ kind: "store", refusal: { code: "diskFull" } }, AGENT)).toBe("the disk is full");
    expect(notReadWords({ kind: "store", refusal: { code: "diskFull" } }, PERSON)).toBe("The disk is full");
  });
});
