import { describe, expect, it } from "vitest";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { Pane } from "../../domain/deck";
import type { PaneActivity } from "../../domain/status";
import { agentAmong, agentOn, holderDotView, memberDot } from "./holderView";

const FACTS = { underWay: ["in-progress", "blocked", "review"] as TaskStatus[], person: "user" };
const WORKING: PaneActivity = { state: "working", since: 1 };
const WAITING: PaneActivity = { state: "waiting", since: 1, reason: "permission" };
const member = (id: string, role: string, idle?: Pane["idle"]) => ({ id, team: { teamId: "team-1", role, roleId: role }, idle });

describe("the agent a task shows", () => {
  const task = { kind: "task", status: "in-progress", assignee: "impl-1" } as const;

  it("is its holder's, of a task under way", () => {
    for (const status of FACTS.underWay) expect(agentOn({ ...task, status }, FACTS)).toBe("impl-1");
  });

  it("is none for work parked, queued or closed, for work nobody or the person has, and for an epic", () => {
    for (const status of ["backlog", "todo", "done", "cancelled"] as const) expect(agentOn({ ...task, status }, FACTS)).toBeNull();
    expect(agentOn({ ...task, assignee: null }, FACTS)).toBeNull();
    expect(agentOn({ ...task, assignee: "user" }, FACTS)).toBeNull();
    expect(agentOn({ ...task, kind: "epic" }, FACTS)).toBeNull();
  });
});

describe("where a role works", () => {
  const members = [member("pane-1", "lead", { reason: "waking", origin: "restore" }), member("pane-2", "impl-1", { reason: "suspended", at: "2026-12-01T00:00:00Z" }), member("pane-3", "impl-2"), member("pane-4", "impl-2")];

  it("is its one pane, up, on its way up or stopped; none with nobody in the role; unclear with two", () => {
    expect(agentAmong(members, "lead")).toEqual({ role: "lead", pane: { kind: "pane", paneId: "pane-1", stopped: false } });
    expect(agentAmong(members, "impl-1").pane).toEqual({ kind: "pane", paneId: "pane-2", stopped: true });
    expect(agentAmong(members, "tester-1").pane).toEqual({ kind: "none" });
    expect(agentAmong(members, "impl-2").pane).toEqual({ kind: "unclear" });
  });
});

describe("a member's dot", () => {
  it("is what its agent does, quiet when it does nothing or says nothing", () => {
    expect(memberDot(false, WORKING)).toBe("working");
    expect(memberDot(false, WAITING)).toBe("waiting");
    expect(memberDot(false, { state: "failed", at: 1, error: "overloaded" })).toBe("failed");
    expect(memberDot(false, { state: "done", at: 1, interrupted: false })).toBe("quiet");
    expect(memberDot(false, undefined)).toBe("quiet");
  });

  it("is suspended for a stopped pane, whatever it said last: its wait asks nothing any more", () => {
    expect(memberDot(true, WAITING)).toBe("suspended");
    expect(memberDot(true, undefined)).toBe("suspended");
  });
});

describe("the dot in words", () => {
  const at = (stopped: boolean) => ({ role: "impl-1", pane: { kind: "pane", paneId: "pane-2", stopped } }) as const;

  it("says what the agent does, with the way to its pane", () => {
    const go = { paneId: "pane-2", label: "Go to impl-1's pane" };
    expect(holderDotView(at(false), WAITING)).toEqual({ className: "team-dot team-dot--waiting", state: "waits for you", words: "impl-1's agent waits for you", go });
    expect(holderDotView(at(true), WAITING)).toEqual({ className: "team-dot team-dot--suspended", state: "suspended", words: "impl-1's agent is suspended", go });
  });

  it("says why there is no pane to go to, and offers no way", () => {
    expect(holderDotView({ role: "impl-2", pane: { kind: "none" } }, undefined)).toMatchObject({ words: "No impl-2 on the team", go: null });
    expect(holderDotView({ role: "impl-2", pane: { kind: "unclear" } }, undefined)).toMatchObject({ words: "Two agents on the team are impl-2", go: null });
  });
});
