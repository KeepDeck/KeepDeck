import { describe, expect, it } from "vitest";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { AgentDown, AgentLifecycle } from "../../domain/deck";
import type { PaneActivity } from "../../domain/status";
import type { TaskFacts } from "../../ipc/generated/tasks/TaskFacts";
import { task } from "./madeBoard.test-support";
import { agentAmong, agentOn, holderDotView } from "./holderView";

const FACTS = { underWay: ["in-progress", "blocked", "review"] as TaskStatus[], person: "user" };
const NONE_UNDER: Record<TaskStatus, number> = { backlog: 0, todo: 0, "in-progress": 0, blocked: 0, review: 0, done: 1, cancelled: 0 };
const WORKING: PaneActivity = { state: "working", since: 1 };
const WAITING: PaneActivity = { state: "waiting", since: 1, reason: "permission" };
const UP: AgentLifecycle = { kind: "running" };
const member = (id: string, role: string) => ({ id, team: { teamId: "team-1", role, roleId: role } });

describe("the agent a task shows", () => {
  const held = (status: TaskStatus, assignee: string | null = "impl-1", facts: Partial<TaskFacts> = {}) => agentOn(task(1, status, facts, { assignee }), FACTS);

  it("is its holder's, of a task under way", () => {
    for (const status of FACTS.underWay) expect(held(status)).toBe("impl-1");
  });

  it("is none for work parked, queued or closed, and for work nobody or the person has", () => {
    for (const status of ["backlog", "todo", "done", "cancelled"] as const) expect(held(status)).toBeNull();
    expect(held("in-progress", null)).toBeNull();
    expect(held("in-progress", "user")).toBeNull();
  });
});

describe("the agent a parent shows", () => {
  const parent = (underWayBelow: boolean) => agentOn(task(1, "in-progress", { epicTasks: { counts: NONE_UNDER, progress: { done: 1, open: 0, cancelled: 0 } }, underWayBelow }, { assignee: "impl-1" }), FACTS);

  it("is none while work under it is under way, and its holder's once that is done or not begun", () => {
    expect([parent(true), parent(false)]).toEqual([null, "impl-1"]);
  });
});

describe("where a role works", () => {
  const members = [member("pane-1", "lead"), member("pane-3", "impl-2"), member("pane-4", "impl-2")];

  it("is its one pane; none with nobody in the role; unclear with two", () => {
    expect(agentAmong(members, "lead")).toEqual({ role: "lead", pane: { kind: "pane", paneId: "pane-1" } });
    expect(agentAmong(members, "tester-1").pane).toEqual({ kind: "none" });
    expect(agentAmong(members, "impl-2").pane).toEqual({ kind: "unclear" });
  });
});

describe("the dot in words", () => {
  const at = { role: "impl-1", pane: { kind: "pane", paneId: "pane-2" } } as const;

  it("says what the agent does, with the way to its pane", () => {
    const go = { paneId: "pane-2", tip: "Go to impl-1's pane", name: "impl-1's agent waits for you. Go to impl-1's pane" };
    expect(holderDotView(at, UP, WAITING)).toEqual({ className: "team-dot team-dot--waiting", state: "waits for you", words: "impl-1's agent waits for you", go });
    // A finished turn is not told here.
    const quiet = { className: "team-dot team-dot--idle", state: "quiet", go: { ...go, name: "impl-1's agent is quiet. Go to impl-1's pane" } };
    for (const activity of [{ state: "done", at: 1, interrupted: false } as const, undefined]) expect(holderDotView(at, UP, activity)).toMatchObject(quiet);
    expect(holderDotView(at, { kind: "restarting" }, WAITING)).toMatchObject({ state: "restarting", words: "impl-1's agent is restarting" });
    expect(holderDotView(at, { kind: "starting" }, undefined)).toMatchObject({ className: "team-dot team-dot--starting", state: "starting" });
  });

  it("says how an agent that is down stands, as every other place does, whatever it said last", () => {
    const down = (why: AgentDown) => holderDotView(at, { kind: why }, WAITING);
    expect(down("suspended")).toMatchObject({ className: "team-dot team-dot--stopped", state: "is suspended", words: "impl-1's agent is suspended", go: { paneId: "pane-2" } });
    expect(down("exited")).toMatchObject({ className: "team-dot team-dot--stopped", state: "has exited" });
    expect(down("worktree-missing").state).toBe("has lost its directory");
  });

  it("names the way by the word that is seen, whatever the agent does", () => {
    const does: (PaneActivity | undefined)[] = [WORKING, WAITING, { state: "failed", at: 1, error: "overloaded" }, undefined];
    const views = [...does.map((activity) => holderDotView(at, UP, activity)), holderDotView(at, { kind: "stopped" }, WORKING)];
    for (const { state, go } of views) expect(go?.name).toContain(state);
  });

  it("says why there is no pane to go to, and offers no way", () => {
    expect(holderDotView({ role: "impl-2", pane: { kind: "none" } }, null, undefined)).toMatchObject({ words: "No impl-2 on the team", go: null });
    expect(holderDotView({ role: "impl-2", pane: { kind: "unclear" } }, null, undefined)).toMatchObject({ words: "Two agents on the team are impl-2", go: null });
  });
});
