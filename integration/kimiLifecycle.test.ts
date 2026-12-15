import { describe, expect, it, vi } from "vitest";
import { watchMatches, watchProject } from "@keepdeck/plugin-api";
import { normalizeKimiStatus } from "../plugins/kimi/src/status";
import { kimiRecords } from "../plugins/kimi/src/tail";
import { createAgentStatusTracker } from "../src/app/agentStatusTracker";
import { present } from "@keepdeck/plugin-api/testing";

function setup() {
  const tracker = createAgentStatusTracker();
  tracker.registerNormalizer("kimi", normalizeKimiStatus);
  const hook = (name: string, at: number) => tracker.report("pane", {
    agent: "kimi", event: { hook_event_name: name, session_id: "shared" },
  }, at);
  const wire = (...rows: Record<string, unknown>[]) => {
    const records = rows.flatMap((row) => {
      const line = { agentId: "main", ...row };
      const watch = kimiRecords.watches.find((candidate) => watchMatches(candidate, line));
      return watch ? [watchProject(watch, line)] : [];
    });
    tracker.report("pane", { agent: "kimi", kind: "store.batch", records }, 9999);
  };
  return { tracker, hook, wire, activity: () => tracker.getSnapshot().panes.get("pane") };
}

describe("Kimi lifecycle through the real status tracker", () => {
  it("keeps an active goal open across separate polls and waits for the final notification turn", () => {
    const { wire, activity } = setup();
    wire({ type: "goal.create", time: 90 }, { type: "turn.prompt", time: 100 });
    wire({ type: "goal.update", time: 150, tokensUsed: 60 },
      { type: "turn.ended", time: 200, reason: "completed", continuation: "none" });
    expect(activity()?.state).toBe("working");
    wire({ type: "turn.prompt", time: 202 });
    wire({ type: "goal.update", time: 300, status: "complete" }, { type: "goal.clear", time: 300 });
    expect(activity()?.state).toBe("working");
    wire({ type: "turn.ended", time: 310, reason: "completed", continuation: "turn" });
    expect(activity()?.state).toBe("working");
    wire({ type: "turn.prompt", time: 311 }, { type: "turn.ended", time: 400, reason: "completed" });
    expect(activity()).toEqual({ state: "done", at: 400, interrupted: false });
  });

  it.each(["blocked", "paused", "complete", "clear"])("releases a held end when a goal becomes %s between turns", (status) => {
    const { wire, activity } = setup();
    wire({ type: "turn.prompt", time: 100 }, { type: "goal.update", time: 110, status: "active" });
    wire({ type: "turn.ended", time: 200, reason: "completed" });
    expect(activity()?.state).toBe("working");
    wire({ type: status === "clear" ? "goal.clear" : "goal.update", time: 210, status });
    expect(activity()).toEqual({ state: "done", at: 210, interrupted: false });
  });

  it("does not hold cancellation or failure, or carry the goal into the next request", () => {
    const { wire, activity } = setup();
    wire({ type: "goal.create", time: 80 }, { type: "turn.prompt", time: 100 },
      { type: "turn.ended", time: 150, reason: "cancelled" });
    expect(activity()).toMatchObject({ state: "done", interrupted: true });
    wire({ type: "goal.update", time: 160, status: "active" }, { type: "turn.prompt", time: 170 },
      { type: "turn.ended", time: 180, reason: "failed" });
    expect(activity()?.state).toBe("failed");
    wire({ type: "turn.prompt", time: 190 }, { type: "turn.ended", time: 200, reason: "completed" });
    expect(activity()).toEqual({ state: "done", at: 200, interrupted: false });
  });

  it("ignores Stop until the main agent's wire reports completion", () => {
    const { tracker, hook, wire, activity } = setup();
    hook("UserPromptSubmit", 100);
    const changed = vi.fn();
    tracker.subscribe(changed);
    // Stop does not ask for mail, and it also fires for child agents without
    // identifying who stopped. Only the main wire can finish this pane.
    hook("Stop", 200);
    expect(activity()).toEqual({ state: "working", since: 100 });
    expect(changed).not.toHaveBeenCalled();
    wire({ type: "turn.ended", time: 300, reason: "completed" });
    expect(activity()).toEqual({ state: "done", at: 300, interrupted: false });
  });

  it("a child's stop, cancellation or failure never closes the main turn", () => {
    const { hook, wire, activity } = setup();
    hook("UserPromptSubmit", 100);
    for (const event of ["Stop", "Interrupt", "StopFailure"]) hook(event, 200);
    wire({ type: "turn.ended", agentId: "child", time: 250, reason: "completed" });
    expect(activity()).toEqual({ state: "working", since: 100 });
    wire({ type: "turn.ended", time: 300, reason: "cancelled" });
    expect(activity()).toEqual({ state: "done", at: 300, interrupted: true });
  });

  it("a background notification starts real work without another human prompt", () => {
    const { tracker, hook, wire, activity } = setup();
    hook("UserPromptSubmit", 100);
    wire({ type: "turn.ended", time: 200, reason: "completed" });
    wire({ type: "turn.prompt", time: 300 });
    expect(activity()).toEqual({ state: "working", since: 300 });
    wire({ type: "turn.ended", time: 250, reason: "completed" });
    expect(activity()?.state).toBe("working");
    tracker.clear("pane");
    wire({ type: "turn.prompt", time: 400 });
    expect(activity()).toEqual({ state: "working", since: 400 });
  });

  it("holds an ending behind detached work and settles a wake atomically", () => {
    const { tracker, hook, wire, activity } = setup();
    hook("UserPromptSubmit", 100);
    const info = { taskId: "task-1", detached: true };
    wire({ type: "task.started", time: 150, info }, { type: "turn.ended", time: 200, reason: "completed" });
    expect(activity()?.state).toBe("working");
    const observed: string[] = [];
    tracker.subscribe(() => observed.push(present(activity(), "the Kimi pane").state));
    wire({ type: "task.terminated", time: 300, info }, { type: "turn.prompt", time: 300 });
    expect(observed).toEqual(["working"]);
    wire({ type: "turn.ended", time: 400, reason: "failed", error: { name: "rate_limit", message: "limited" } });
    expect(activity()).toEqual({ state: "failed", at: 400, error: "rate_limit", detail: "limited" });
  });
});
