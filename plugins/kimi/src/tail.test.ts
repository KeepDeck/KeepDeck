import { describe, expect, it, vi } from "vitest";
import { watchMatches, watchProject } from "@keepdeck/plugin-api";
import { kimiPermissionMode, kimiRecords, kimiTail } from "./tail";
import { normalizeKimiStatus } from "./status";
import { present } from "@keepdeck/plugin-api/testing";

const project = (record: Record<string, unknown>) => {
  const watch = kimiRecords.watches.find((candidate) => watchMatches(candidate, record));
  return watch ? watchProject(watch, record) : null;
};

describe("the mode kimi's main agent says it runs in", () => {
  it("maps kimi's names by meaning: its never-ask auto is YOLO, its ask-when-needed yolo is not", () => {
    expect(kimiPermissionMode("auto")).toBe("yolo");
    expect(kimiPermissionMode("yolo")).toBe("auto");
    expect(kimiPermissionMode("manual")).toBe("ask");
    expect(kimiPermissionMode("plan")).toBeNull();
  });

  it("carries the main agent's mode record and reads it at its own time; a child's is not the pane's", () => {
    const record = project({ type: "permission.set_mode", agentId: "main", mode: "auto", time: 300 });
    expect(record).toEqual({ type: "permission.set_mode", agentId: "main", mode: "auto", time: 300 });
    expect(kimiRecords.read(present(record, "the record"))).toEqual({ kind: "permission-mode", at: 300, mode: "yolo" });
    expect(project({ type: "permission.set_mode", agentId: "agent-1", mode: "manual", time: 300 })).toBeNull();
  });

  it("reaches the host as a mode edge through the status normalizer", () => {
    const record = present(project({ type: "permission.set_mode", agentId: "main", mode: "manual", time: 300 }), "the record");
    const normalized = normalizeKimiStatus({ agent: "kimi", kind: "store.record", record }, 999);
    expect(normalized && "events" in normalized ? normalized.events : []).toEqual([
      { kind: "permission-mode", at: 300, mode: "ask" },
    ]);
  });
});

describe("Kimi's main wire lifecycle", () => {
  it("projects goal state and continuation without the objective, reasons or model output", () => {
    for (const type of ["goal.create", "goal.update", "goal.clear"]) {
      const row = { type, agentId: "main", time: 100, status: "paused" };
      expect(project({ ...row, objective: "private", reason: "private", tokensUsed: 123 })).toEqual(row);
      expect(project({ ...row, agentId: "child" })).toBeNull();
    }
    const end = { type: "turn.ended", agentId: "main", time: 200, reason: "completed", continuation: "turn" };
    expect(project({ ...end, response: "private" })).toEqual(end);
    expect(kimiRecords.read(end)).toEqual({ kind: "parked", at: 200 });
    expect(kimiRecords.read({ ...end, reason: "cancelled" })?.kind).toBe("interrupted");
  });

  it("carries only main-agent metadata, never prompts or task output", () => {
    expect(project({ type: "turn.prompt", agentId: "main", time: 100, input: ["private"] }))
      .toEqual({ type: "turn.prompt", agentId: "main", time: 100 });
    expect(project({ type: "turn.prompt", agentId: "agent-1", time: 100 })).toBeNull();
    expect(project({ type: "task.terminated", agentId: "main", time: 200,
      info: { taskId: "task-1", detached: true, description: "private" }, outputTail: "private" }))
      .toEqual({ type: "task.terminated", agentId: "main", time: 200, "info.taskId": "task-1", "info.detached": true });
  });

  it("reports the main agent's compaction without its summary, a running turn's too", () => {
    const row = { type: "context.apply_compaction", agentId: "main", time: 200 };
    const record = present(project({ ...row, summary: "private", contextSummary: "private", tokensBefore: 9 }), "the record");
    expect(record).toEqual(row);
    expect(project({ ...row, agentId: "agent-1" })).toBeNull();
    const started = normalizeKimiStatus({ agent: "kimi", event: { hook_event_name: "UserPromptSubmit" } }, 100);
    const state = started && "state" in started ? started.state : undefined;
    expect(normalizeKimiStatus({ agent: "kimi", kind: "store.record", record }, 999, { state }))
      .toMatchObject({ events: [{ kind: "context-compacted", at: 200 }] });
  });

  it.each([
    ["completed", { kind: "turn-end", at: 200 }],
    ["cancelled", { kind: "interrupted", at: 200, scope: "main" }],
    ["blocked", { kind: "interrupted", at: 200, scope: "main" }],
    ["failed", { kind: "turn-failed", at: 200, error: "rate_limit", detail: "limited" }],
  ])("uses the actual %s ending", (reason, expected) => {
    const record = project({ type: "turn.ended", agentId: "main", time: 200, reason,
      error: { name: "rate_limit", message: "limited" } });
    expect(kimiRecords.read(present(record, "the record"))).toEqual(expected);
  });

  it("refuses malformed, undated, foreign and unknown endings", () => {
    for (const extra of [{ time: NaN }, { time: "200" }, { time: -1 }, { agentId: "child" }, { reason: "future" }]) {
      expect(kimiRecords.read({ type: "turn.ended", agentId: "main", time: 200, reason: "completed", ...extra })).toBeNull();
    }
    expect(kimiRecords.read({ type: "turn.ended", agentId: "main", time: 200, reason: "failed" }))
      .toEqual({ kind: "turn-failed", at: 200, error: "unknown" });
  });

  it("brackets only named detached tasks", () => {
    for (const type of ["task.started", "task.terminated"]) {
      const base = { type, agentId: "main", time: 200, "info.taskId": "task-1" };
      expect(kimiRecords.read({ ...base, "info.detached": true })?.kind)
        .toBe(type === "task.started" ? "agent-turn-start" : "agent-turn-end");
      expect(kimiRecords.read({ ...base, "info.detached": false })).toBeNull();
      expect(kimiRecords.read({ ...base, "info.detached": true, "info.taskId": "" })).toBeNull();
    }
  });

  it("uses the reported path or reuses history discovery for an exact resumed session", async () => {
    const listing = vi.fn(async () => ({
      stubs: [{ sessionId: "session_one", ref: "/one/agents/main/wire.jsonl", mtime: 1, size: 1 }],
      complete: true,
    }));
    // The strict list is never the one asked while the honest listing exists.
    const list = async (): Promise<never> => {
      throw new Error("kimiTail asked the legacy list");
    };
    const tail = kimiTail({ list, listing });
    expect(await tail.follow({ sessionId: "one", store: "/reported", cwd: null })).toEqual({ path: "/reported" });
    expect(listing).not.toHaveBeenCalled();
    expect(await tail.follow({ sessionId: null, store: null, cwd: null })).toBeNull();
    expect(await tail.follow({ sessionId: "one", store: null, cwd: null })).toEqual({ path: "/one/agents/main/wire.jsonl" });
    expect(await tail.follow({ sessionId: "unknown", store: null, cwd: null })).toBeNull();
  });
});
