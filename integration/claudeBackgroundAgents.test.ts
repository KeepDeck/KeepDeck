import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Workspace } from "../src/domain/deck";
import { createWorkspaceInstance } from "../src/domain/workspaceInstance";
import { initActivityNotifications } from "../src/app/notificationProducers";
import { createAgentStatusTracker } from "../src/app/agentStatusTracker";
import { watchMatches, watchProject } from "@keepdeck/plugin-api/testing";
import { claudeTail } from "../plugins/claude/src/tail";
import { normalizeClaudeStatus } from "../plugins/claude/src/status";

const center = vi.hoisted(() => ({
  notify: vi.fn(),
}));
vi.mock("../src/app/notificationCenter", () => center);
vi.mock("../src/app/settingsManager", () => ({
  getSettings: () => ({
    notifications: { enabled: true, mode: "system-and-app", mutedPlugins: [] },
  }),
}));
vi.mock("../src/app/updateManager", () => ({
  subscribeUpdates: () => () => {},
  getUpdateState: () => ({ phase: "idle", version: null }),
}));

const agents = [
  {
    id: "claude",
    label: "Claude",
    command: "claude",
    features: [],
    installed: true,
    path: null,
  },
];
const workspaceInstance = createWorkspaceInstance();

function deckWith(): Workspace[] {
  return [
    {
      id: "ws-1",
      instance: workspaceInstance,
      name: "Alpha",
      folders: [{ id: "root", path: "/repo" }],
      worktreeBaseDir: null,
      teams: [{ id: "team-1", name: "Alpha", location: { kind: "attached", cwd: "/repo" } }],
      panes: [{ id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }],
    },
  ];
}

/**
 * Replay both sources through the plugin, tracker and notification producer.
 * A transient completion is observable even if the next record repairs it.
 */
describe.each(["mod", "transcript"])("Claude turn completion via %s", (source) => {
  let tracker: ReturnType<typeof createAgentStatusTracker>;
  let stop: () => void;

  beforeEach(() => {
    center.notify.mockClear();
    tracker = createAgentStatusTracker();
    tracker.registerNormalizer("claude", normalizeClaudeStatus);
    stop = initActivityNotifications(tracker, () => ({
      workspaces: deckWith(),
      agents,
    }));
  });

  afterEach(() => stop());

  /** One hook payload, wrapped as the shell reporter wraps it. */
  const hook = (event: Record<string, unknown>, at: number) =>
    tracker.report("pane-1", { agent: "claude", event }, at);
  const activity = () => tracker.getSnapshot().panes.get("pane-1");

  const record = (at: number, fields: Record<string, unknown>) => {
    if (source !== "transcript") return;
    const raw = { ...fields, timestamp: new Date(at).toISOString(), isSidechain: false };
    const records = claudeTail.watches.filter((w) => watchMatches(w, raw)).map((w) => watchProject(w, raw));
    tracker.report("pane-1", { agent: "claude", kind: "store.batch", records }, at + 100);
  };
  const complete = (at: number) => {
    if (source === "mod") hook({ hook_event_name: "KeepDeckTurnComplete" }, at);
    else record(at, { type: "system", subtype: "turn_duration" });
  };

  it.each([false, true])("recognizes Esc during goal evaluation (repeated check=%s)", (repeat) => {
    hook({ hook_event_name: "UserPromptSubmit" }, 100);
    if (repeat) {
      hook({ hook_event_name: "Stop" }, 150);
      record(160, { type: "attachment", attachment: { type: "goal_status", met: false } });
      record(161, { type: "system", subtype: "stop_hook_summary", hasOutput: true });
    }
    hook({ hook_event_name: "Stop" }, 200);
    if (!repeat) {
      // The poll can deliver the whole file fragment after the hook.
      record(90, { type: "attachment", attachment: { type: "goal_status", sentinel: true, met: false } });
    }
    record(180, { type: "assistant", uuid: "answer", message: { stop_reason: "end_turn" } });
    if (!repeat) record(181, { type: "attachment", uuid: "snapshot", attachment: { type: "prompt_snapshot" } });
    if (source === "mod") hook({ hook_event_name: "KeepDeckInterrupt" }, 240);
    else record(240, {
      type: "system", subtype: "stop_hook_summary", parentUuid: repeat ? "answer" : "snapshot",
      hookCount: 2, hasOutput: false, preventedContinuation: false,
    });
    expect(activity()).toEqual({ state: "done", at: 240, interrupted: true });
    expect(center.notify).not.toHaveBeenCalled();
  });

  it.each([true, false])("stays active across goal checks until the turn ends (met=%s)", (met) => {
    hook({ hook_event_name: "UserPromptSubmit" }, 100);
    const running = tracker.getSnapshot();
    record(101, { type: "attachment", attachment: { type: "goal_status", met: false, sentinel: true } });
    hook({ hook_event_name: "Stop", background_tasks: [] }, 200);
    record(210, { type: "attachment", attachment: { type: "goal_status", met: false } });
    record(211, { type: "system", subtype: "stop_hook_summary", hasOutput: true, preventedContinuation: false });
    hook({ hook_event_name: "PostToolUse" }, 300);
    hook({ hook_event_name: "Stop", background_tasks: [], stop_hook_active: true }, 400);
    record(410, { type: "attachment", attachment: { type: "goal_status", met } });
    record(411, { type: "system", subtype: "stop_hook_summary", hasOutput: !met, preventedContinuation: false });
    expect(tracker.getSnapshot()).toBe(running);
    expect(center.notify).not.toHaveBeenCalled();
    complete(420);
    complete(420);
    expect(activity()).toEqual({ state: "done", at: 420, interrupted: false });
    expect(center.notify).toHaveBeenCalledOnce();
  });

  const runningSubagent = {
    id: "acb5bea0d1b3101fd",
    type: "subagent",
    status: "running",
    description: "Sleep then report",
    agent_type: "general-purpose",
  };

  it("keeps the most recent Stop across late records and ignores repeated confirmations", () => {
    hook({ hook_event_name: "UserPromptSubmit" }, 100);
    hook({ hook_event_name: "Stop", background_tasks: [] }, 200);
    hook({ hook_event_name: "Stop", background_tasks: [runningSubagent] }, 300);
    record(250, { type: "system", subtype: "turn_duration" });
    complete(350);
    complete(350);
    expect(activity()).toEqual({ state: "working", since: 100 });
    expect(center.notify).not.toHaveBeenCalled();
    hook({ hook_event_name: "UserPromptSubmit" }, 400);
    hook({ hook_event_name: "Stop", background_tasks: [] }, 500);
    complete(510);
    expect(center.notify).toHaveBeenCalledOnce();
  });

  it("joins a confirmation that reached the tracker while mail delivery was settling", () => {
    hook({ hook_event_name: "UserPromptSubmit" }, 100);
    const stop = tracker.prepare("pane-1", {
      agent: "claude", event: { hook_event_name: "Stop", background_tasks: [runningSubagent] },
    }, 200);
    complete(210);
    stop.finish();
    expect(activity()).toEqual({ state: "working", since: 100 });
    expect(center.notify).not.toHaveBeenCalled();
    hook({ hook_event_name: "UserPromptSubmit" }, 400);
    const final = tracker.prepare("pane-1", {
      agent: "claude", event: { hook_event_name: "Stop", background_tasks: [] },
    }, 500);
    complete(510);
    final.finish();
    expect(activity()).toEqual({ state: "done", at: 510, interrupted: false });
    expect(center.notify).toHaveBeenCalledOnce();
  });

  it("stays working across the whole background window, and finishes once", () => {
    hook({ hook_event_name: "UserPromptSubmit" }, 100);
    expect(activity()).toEqual({ state: "working", since: 100 });

    // The main thread launches the background agent and replies.
    hook({ hook_event_name: "PostToolUse", tool_name: "Agent" }, 200);
    hook(
      {
        hook_event_name: "Stop",
        last_assistant_message: "LAUNCHED",
        background_tasks: [runningSubagent],
      },
      300,
    );
    complete(301);
    // THE REGRESSION: this Stop used to read as "Done" and announce a turn
    // that had not finished. The phase must not restart either — the age is
    // "how long since you could have walked away", and the user could not.
    expect(activity()).toEqual({ state: "working", since: 100 });
    expect(center.notify).not.toHaveBeenCalled();

    // The subagent's OWN tool calls reach the armed hook (they carry
    // `agent_id`); they must not disturb the pane either way.
    hook({ hook_event_name: "PostToolUse", agent_id: runningSubagent.id }, 400);
    hook({ hook_event_name: "PostToolUse", agent_id: runningSubagent.id }, 500);
    expect(activity()).toEqual({ state: "working", since: 100 });

    // The finished background work wakes the session — a machine-injected
    // turn, indistinguishable from a typed one at the hook.
    hook({ hook_event_name: "UserPromptSubmit" }, 600);
    expect(activity()).toEqual({ state: "working", since: 600 });

    // Only now, with nothing left in flight, is the turn over.
    hook({ hook_event_name: "Stop", background_tasks: [] }, 700);
    complete(701);
    expect(activity()).toEqual({ state: "done", at: 701, interrupted: false });
    expect(center.notify).toHaveBeenCalledTimes(1);
    expect(center.notify).toHaveBeenCalledWith(
      expect.objectContaining({ title: "Claude 1 finished" }),
    );
  });

  it("a question raised inside the background window reaches the user", () => {
    hook({ hook_event_name: "UserPromptSubmit" }, 100);
    hook({ hook_event_name: "Stop", background_tasks: [runningSubagent] }, 200);
    complete(201);
    expect(center.notify).not.toHaveBeenCalled();

    // The window runs for minutes, and a background agent that needs
    // approval has a dialog UP that the user can answer — the banner's job
    // is to send them to look. Suppressing it was tried and strands the very
    // work the parking protects, because nothing else can end the window.
    hook(
      { hook_event_name: "Notification", notification_type: "permission_prompt" },
      300,
    );
    expect(activity()).toEqual({
      state: "waiting",
      since: 300,
      reason: "permission",
    });
    expect(center.notify).toHaveBeenCalledTimes(1);
    expect(center.notify).toHaveBeenLastCalledWith(
      expect.objectContaining({ title: "Claude 1 — needs approval" }),
    );

    // A re-assert of the SAME question is absorbed — the reducer keeps the
    // phase and its identity, so a repeating nudge never re-announces.
    hook(
      { hook_event_name: "Notification", notification_type: "permission_prompt" },
      306,
    );
    expect(center.notify).toHaveBeenCalledTimes(1);
  });

  it("a backgrounded shell task alone does not hold the turn open", () => {
    // The user parked it deliberately and nothing wakes the session when it
    // ends. Parking on it made one `npm run dev` swallow every later
    // "finished" for the rest of the session.
    hook({ hook_event_name: "UserPromptSubmit" }, 100);
    hook(
      {
        hook_event_name: "Stop",
        background_tasks: [
          { id: "s1", type: "shell", status: "running", command: "npm run dev" },
        ],
      },
      200,
    );
    complete(201);
    expect(activity()).toEqual({ state: "done", at: 201, interrupted: false });
    expect(center.notify).toHaveBeenCalledTimes(1);
    expect(center.notify).toHaveBeenLastCalledWith(
      expect.objectContaining({ title: "Claude 1 finished" }),
    );
  });

  it("a failed turn stands against the background noise that follows it", () => {
    hook({ hook_event_name: "UserPromptSubmit" }, 100);
    hook(
      {
        hook_event_name: "StopFailure",
        error: "rate_limit",
        background_tasks: [runningSubagent],
      },
      200,
    );
    const failed = { state: "failed", at: 200, error: "rate_limit" };
    expect(activity()).toEqual(failed);

    // Surviving agents keep reporting; none of it un-fails the turn.
    center.notify.mockClear();
    hook({ hook_event_name: "PostToolUse", agent_id: runningSubagent.id }, 300);
    hook({ hook_event_name: "Stop", background_tasks: [runningSubagent] }, 400);
    complete(401);
    hook(
      { hook_event_name: "Notification", notification_type: "agent_needs_input" },
      500,
    );
    expect(activity()).toEqual(failed);
    expect(center.notify).not.toHaveBeenCalled();
  });

  it("an interrupt during the background window ends the turn honestly", () => {
    hook({ hook_event_name: "UserPromptSubmit" }, 100);
    hook({ hook_event_name: "Stop", background_tasks: [runningSubagent] }, 200);
    complete(201);
    expect(activity()).toEqual({ state: "working", since: 100 });

    if (source === "mod") hook({ hook_event_name: "KeepDeckInterrupt" }, 300);
    else record(300, { type: "user", interruptedMessageId: "msg_1" });
    expect(activity()).toEqual({ state: "done", at: 300, interrupted: true });
    // The user's own hand — nothing to announce.
    expect(center.notify).not.toHaveBeenCalled();
  });
});
