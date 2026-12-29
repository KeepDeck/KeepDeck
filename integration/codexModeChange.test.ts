import { describe, expect, it } from "vitest";
import { present, watchMatches, watchProject } from "@keepdeck/plugin-api/testing";
import { normalizeCodexStatus } from "../plugins/codex/src/status";
import { codexRecords } from "../plugins/codex/src/tail";
import { createAgentStatusTracker } from "../src/app/agentStatusTracker";

// Shapes from the serde types of codex rust-v0.180.0, not from a live file.
const START = Date.parse("2026-12-29T10:00:00Z");
const iso = (second: number) => new Date(START + second * 1000).toISOString();
const applied = (second: number, approval_policy: unknown, profile: string, thread_id: string | undefined = "own") => ({
  timestamp: iso(second),
  type: "event_msg",
  payload: {
    type: "thread_settings_applied",
    ...(thread_id && { thread_id }),
    thread_settings: {
      model: "gpt-5", approval_policy, approvals_reviewer: "user",
      permission_profile: { type: profile }, active_permission_profile: { id: ":danger-full-access" },
    },
  },
});
const turn = (second: number, approval_policy: string, type: string) => ({
  timestamp: iso(second), type: "turn_context", payload: { model: "gpt-5", approval_policy, sandbox_policy: { type } },
});

function setup() {
  const tracker = createAgentStatusTracker();
  tracker.registerNormalizer("codex", normalizeCodexStatus);
  const tail = (line: Readonly<Record<string, unknown>>, conversation: string | null = "own", batch: object = {}) => {
    const watch = present(codexRecords.watches.find((candidate) => watchMatches(candidate, line)), "a Codex watch");
    tracker.prepare("pane", {
      agent: "codex", kind: "store.batch", records: [watchProject(watch, line)],
      ...batch,
    }, START, conversation).finish();
    return tracker.getSnapshot().modes.get("pane");
  };
  return { tracker, tail };
}

describe("a Codex mode changed between turns", () => {
  it("follows the change both ways with no turn started, and the next turn's own word after it", () => {
    const { tracker, tail } = setup();
    expect(tail(turn(0, "never", "danger-full-access"))).toBe("yolo");
    expect(tail(applied(10, "on-request", "managed"))).toBe("ask");
    expect(tail(applied(20, "never", "disabled"))).toBe("yolo");
    expect(tail(applied(30, { granular: { rules: true } }, "disabled"))).toBe("ask");
    expect(tail(applied(40, "never", "managed"))).toBe("auto");
    expect(tail(turn(50, "never", "danger-full-access"))).toBe("yolo");
    expect(tracker.getSnapshot().panes.size).toBe(0);
  });

  it("takes no word from another thread, an unnamed one, or while its own is unknown", () => {
    const { tail } = setup();
    tail(turn(0, "on-request", "read-only"));
    expect(tail(applied(10, "never", "disabled", "ancestor"))).toBe("ask");
    expect(tail(applied(10, "never", "disabled", ""))).toBe("ask");
    expect(tail(applied(10, "never", "disabled"), null)).toBe("ask");
  });

  it("publishes no mode from a record read again, and none older than the one in hand", () => {
    const { tail } = setup();
    expect(tail(applied(10, "never", "disabled"), "own", { reconcile: true })).toBeUndefined();
    expect(tail(applied(20, "on-request", "managed"))).toBe("ask");
    expect(tail(applied(10, "never", "disabled"))).toBe("ask");
  });
});
