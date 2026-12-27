import { describe, expect, it } from "vitest";
import type { AgentReach } from "../domain/deck";
import type { PaneActivity } from "../domain/status";
import { agentMark, foldMarks } from "./agentMark";

const UP: AgentReach = { kind: "running" };
const STARTING: AgentReach = { kind: "starting" };
const down = (why: Extract<AgentReach, { kind: "down" }>["why"]): AgentReach => ({ kind: "down", why });
const READY: PaneActivity = { state: "ready", since: 1 };
const WAITING: PaneActivity = { state: "waiting", since: 1, reason: "permission" };

describe("an agent's mark", () => {
  it("tells apart an agent up and free, one on its way up and one that does not run", () => {
    expect(agentMark(UP, READY)).toBe("idle");
    expect(agentMark(UP, undefined)).toBe("idle");
    // Not known to run yet is no claim that it is free.
    for (const reach of [STARTING, null]) expect(agentMark(reach, undefined)).toBe("starting");
    for (const why of ["suspended", "exited", "failed-to-start"] as const) expect(agentMark(down(why), undefined)).toBe("stopped");
  });

  it("shows a turn only while lifecycle confirms a running process", () => {
    for (const state of ["working", "waiting", "failed", "done"] as const) {
      expect(agentMark(UP, { state })).toBe(state);
      expect(agentMark(STARTING, { state })).toBe("starting");
      expect(agentMark(null, { state })).toBe("starting");
      expect(agentMark(down("suspended"), { state })).toBe("stopped");
    }
  });

  it("says what an agent that is up does, and of one that is down only that, whatever it said last", () => {
    expect(agentMark(UP, WAITING)).toBe("waiting");
    expect(agentMark(down("suspended"), WAITING)).toBe("stopped");
  });
});

describe("the mark of several", () => {
  it("is the loudest thing any of them does", () => {
    expect(foldMarks(["stopped", "done", "working", "idle"])).toBe("working");
    expect(foldMarks(["waiting", "failed"])).toBe("failed");
  });

  it("is stopped only when none of them runs: one up and free is enough, else one on its way", () => {
    expect(foldMarks(["stopped", "starting", "idle"])).toBe("idle");
    expect(foldMarks(["stopped", "starting"])).toBe("starting");
    expect(foldMarks(["stopped", "stopped"])).toBe("stopped");
    expect(foldMarks([])).toBe("stopped");
  });
});
