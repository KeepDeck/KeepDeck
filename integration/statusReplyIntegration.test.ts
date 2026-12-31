import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentStatus } from "@keepdeck/plugin-api";
import {
  attributeClaudeEvent,
  claudeProgram,
  CLAUDE_MAIL_CHANNELS,
  normalizeClaudeStatus,
  renderClaudeMail,
} from "../plugins/claude/src/status";
import {
  attributeCodexEvent,
  CODEX_MAIL_CHANNELS,
  normalizeCodexStatus,
  renderCodexMail,
} from "../plugins/codex/src/status";
import { createAgentStatusTracker } from "../src/app/agentStatusTracker";
import { activateCodex } from "../plugins/codex/src/index.testSupport";
import {
  attributeKimiEvent,
  KIMI_MAIL_CHANNELS,
  kimiProgram,
  normalizeKimiStatus,
  renderKimiMail,
} from "../plugins/kimi/src/status";
import { activityTransition } from "../src/domain/status/transition";
import {
  createAgentStatusChannel,
  type PaneKeyPort,
  type StatusDeclarationsPort,
} from "../src/app/agentStatusChannel";
import { createPaneAttribution } from "../src/app/paneAttribution";
import { deckStoreOf } from "../src/app/deckStore.testSupport";
import type { BridgeReport } from "../src/ipc/bridgeReport";
import type { TerminalFact } from "../src/ipc/generated/terminal/TerminalFact";
import { createMailManager } from "../src/app/mail/mailManager";
import { createHookReplies, type HookReplyDeps } from "../src/app/mail/hookReply";
import { present } from "@keepdeck/plugin-api/testing";
import { log } from "../src/ipc/log";

const ipc = vi.hoisted(() => ({ handler: undefined as ((report: BridgeReport) => void) | undefined }));
vi.mock("../src/ipc/status", () => ({ onAgentStatus: async (fn: typeof ipc.handler) => {
  ipc.handler = fn;
  return () => {};
} }));

const disposers: (() => void)[] = [];
afterEach(() => {
  disposers.splice(0).forEach((dispose) => dispose());
  vi.restoreAllMocks();
});
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const CLAUDE: AgentStatus = {
  program: claudeProgram,
  normalize: normalizeClaudeStatus,
  attribute: attributeClaudeEvent,
  mail: { channels: CLAUDE_MAIL_CHANNELS, render: renderClaudeMail },
};
const CODEX: AgentStatus = {
  normalize: normalizeCodexStatus,
  attribute: attributeCodexEvent,
  mail: { channels: CODEX_MAIL_CHANNELS, render: renderCodexMail },
};
const dialects: { agent: string; status: AgentStatus; version: string }[] = [
  { agent: "claude", status: CLAUDE, version: "2.1.347" },
  { agent: "codex", status: CODEX, version: "0.153.2" },
  { agent: "codex", status: CODEX, version: "0.146.0" },
];

async function setup(dialect = dialects[0], prompt = true) {
  let now = 100;
  vi.spyOn(Date, "now").mockImplementation(() => now);
  const tracker = createAgentStatusTracker();
  const activity = () => tracker.getSnapshot().panes.get("pane");
  const manager = createMailManager({
    activityOf: activity, subscribeActivity: tracker.subscribe,
    subscribeChannels: () => () => {}, wake: () => false,
    asksAtTurnEnd: () => true, now: () => now, schedule: () => () => {},
  });
  let resolve!: (delivered: boolean) => void;
  let reject!: (error: Error) => void;
  const delivery = new Promise<boolean>((yes, no) => { resolve = yes; reject = no; });
  const reply = vi.fn<HookReplyDeps["reply"]>(() => delivery);
  const replies = createHookReplies({ mail: () => manager,
    statusFor: () => dialect.status, versionOf: () => dialect.version, reply,
    teamOf: () => null });
  const deck = deckStoreOf([{ id: "pane", agentType: dialect.agent }]);
  const agents: StatusDeclarationsPort = {
    list: () => [{ entry: { id: dialect.agent, status: dialect.status } }],
    subscribe: () => () => {},
  };
  const released = vi.fn();
  let live = true;
  let terminal = 9;
  let processChanged: (id: string) => void = () => {};
  let tell: (fact: TerminalFact) => void = () => {};
  let began: (paneId: string) => void = () => {};
  let key: Parameters<PaneKeyPort["subscribe"]>[0] = () => {};
  const channel = createAgentStatusChannel(deck, agents, tracker,
    { paneOf: (id) => id === terminal ? "pane" : null, state: () => ({ kind: live ? "live" : "exited", session: terminal }),
      subscribe(fn) { processChanged = fn; return () => {}; }, canReport: () => true,
      onSessionBegan(fn) { began = fn; return () => { began = () => {}; }; } },
    createPaneAttribution({ workspaces: () => deck.getSnapshot().workspaces, reports: () => true, swapSources: () => [] }),
    { subscribe(fn) { key = fn; return () => { key = () => {}; }; } }, replies.answer, () => released,
    { subscribe(fn) { tell = fn; return () => { tell = () => {}; }; } });
  disposers.push(() => { channel.dispose(); manager.dispose(); });
  await Promise.resolve();
  const emit = (name: string, at: number, ask = false, extra: Record<string, unknown> = {}, terminalId = terminal) => {
    now = at;
    present(ipc.handler, "the registered hook handler")({ paneId: "pane", terminalId, payload: {
      agent: dialect.agent, ...(ask ? { reply: "correlation" } : {}),
      event: { hook_event_name: name, session_id: "s1", notification_type: "permission_prompt", ...extra },
    } });
  };
  const program = (state: string, at: number, patch: Partial<Extract<TerminalFact, {kind: "programStatus"}>> = {}) => {
    now = at;
    tell({ kind: "programStatus", session: terminal, app: dialect.agent, state, id: null, reason: null, progress: null, ...patch });
  };
  const press = (at: number) => {
    now = at;
    key("pane", { kind: "key", navigation: false });
  };
  if (prompt) emit("UserPromptSubmit", 100);
  released.mockClear();
  const states: string[] = [];
  tracker.subscribe(() => states.push(activity()?.state ?? "absent"));
  const send = () => manager.send({ roleId: null, team: [], from:{ paneId: "lead", workspaceId: "ws", label: "Lead", role: "lead", team: { id: "team-1" } },
    toPaneId: "pane", kind: "task", body: "Check the parser" });
  const bind = (id: string) => deck.dispatch({ type: "setPaneSession", wsId: "ws-1", paneId: "pane",
    session: { id, boundAt: "2026-01-01T00:00:00Z" }, at: "2026-01-01T00:00:00Z" });
  const rebind = () => { tracker.sessionChanged("pane"); began("pane"); };
  return { tracker, activity, manager, reply, emit, program, press, bind, rebind, states, send, resolve, reject,
    released, channel, fell: (session = terminal) => tell({ kind: "fell", session }),
    restart: () => { terminal++; processChanged("pane"); }, die: () => { live = false; } };
}

describe("terminal reports → agent plugin", () => {
  it("delivers only matching live records, including unnamed clear, outside the mail path", async () => {
    const normalize = vi.fn<NonNullable<AgentStatus["program"]>["normalize"]>((record, at) =>
      record.state === "working" ? { kind: "turn-observed", at } : null);
    const status: AgentStatus = { attribute: () => null, normalize: () => null, program: { app: "build", normalize } };
    const h = await setup({ agent: "demo", status, version: "1" }, false);
    h.program("working", 101, { session: 8, app: "build" });
    h.program("working", 102);
    h.program("working", 103, { app: null });
    h.tracker.report("pane", { agent: "demo", kind: "program.status", record: { app: "build", state: "working" } });
    expect(normalize).not.toHaveBeenCalled();
    h.program("working", 104, { app: "build", id: "tests", progress: 10 });
    expect(h.activity()).toEqual({ state: "working", since: 104 });
    expect(normalize).toHaveBeenCalledWith(
      { app: "build", state: "working", id: "tests", progress: 10, reason: null }, 104, undefined, expect.objectContaining({ generation: 0 }),
    );
    h.program("clear", 105, { app: null });
    expect(normalize).toHaveBeenLastCalledWith(expect.objectContaining({ state: "clear" }), 105, undefined, expect.objectContaining({ generation: 0 }));
    normalize.mockClear();
    h.die();
    h.program("done", 106, { app: "build" });
    expect(normalize).not.toHaveBeenCalled();
    expect(h.released).not.toHaveBeenCalled();
    expect(h.reply).not.toHaveBeenCalled();
  });
});

describe("Claude Code terminal lifecycle", () => {
  const claude = { agent: "claude", status: CLAUDE, version: "2.1.347" };
  const root = { app: "claude-code" };

  it("explains distinct launch reports and repeats without logging reporter fields", async () => {
    const journal = vi.spyOn(log, "info").mockImplementation(() => {});
    const h = await setup(claude, false);
    h.program("idle", 103, { app: "private-app-marker" });
    h.program("blocked", 104, { ...root, id: "private-task-marker", reason: "auth" });
    h.program("working", 105, root);
    h.program("blocked", 110, { ...root, reason: "permission" });
    h.emit("SessionStart", 120, false, { source: "startup", session_id: null });
    h.emit("SessionStart", 130, false, {
      source: "startup", session_id: "private-session-marker", transcript_path: "/private/path-marker",
    });
    expect(h.activity()?.state).toBe("waiting");
    h.program("working", 140, root);
    h.program("blocked", 150, { ...root, reason: "permission" });
    for (let progress = 1; progress <= 3; progress++) {
      h.program("blocked", 150 + progress, { ...root, reason: "permission", progress });
    }
    const lines = journal.mock.calls.map(([, message]) => message);
    const blocks = lines.filter((line) => line.includes("root blocked category=permission"));
    expect(blocks.filter((line) => line.includes(" changed activity=waiting"))).toHaveLength(2);
    expect(blocks.filter((line) => line.includes(" unchanged activity=waiting"))).toHaveLength(1);
    const starts = lines.filter((line) => line.includes("SessionStart unchanged activity=waiting"));
    expect(starts).toHaveLength(2);
    expect(starts[0]).toContain("actor=unknown");
    expect(starts[1]).toContain("actor=main");
    expect(lines.join("\n")).not.toMatch(/private[-/]/);
  });

  it.each(["blocked", "clear", "idle"])("returns to the prompt after trust when the root last said %s", async (last) => {
    const h = await setup(claude, false);
    h.program("blocked", 110, { ...root, reason: "permission" });
    h.press(115);
    if (last !== "blocked") h.program(last, 120, root);
    h.press(125);
    expect(h.activity()?.state).toBe(last === "idle" ? "ready" : "waiting");
    h.send();
    h.manager.announce("pane", "team", "You are impl-1");
    if (last === "clear") h.bind("s1");
    h.emit("SessionStart", 130, true, { source: "startup" });
    if (last !== "clear") h.bind("s1");
    h.resolve(true);
    await flush();
    expect(h.activity()).toEqual({ state: "ready", since: last === "idle" ? 120 : 130 });
    expect(h.states).toEqual(["waiting", "ready"]);
    expect(h.reply.mock.calls[0]?.[2]).toContain("You are impl-1");
    expect(h.manager.waiting("pane")).toBe(1);
    h.rebind();
    expect(h.activity()?.state).toBe("ready");
  });

  it("waits for the terminal to settle a launch dialog on resume", async () => {
    const h = await setup(claude, false);
    h.program("blocked", 110, { ...root, reason: "permission" });
    h.emit("SessionStart", 120, true, { source: "resume" });
    h.emit("SessionStart", 125, false, { source: "startup" });
    expect(h.activity()?.state).toBe("waiting");
    h.program("idle", 130, root);
    h.resolve(true);
    await flush();
    expect(h.states).toEqual(["waiting", "ready"]);
  });

  it.each(["working", "idle"])("keeps an ordinary permission after the root already reported %s", async (phase) => {
    const h = await setup(claude, false);
    h.program(phase, 100, root);
    h.program("blocked", 110, { ...root, reason: "permission" });
    h.emit("SessionStart", 130, false, { source: "startup" });
    expect(h.activity()).toEqual({ state: "waiting", since: 110, reason: "permission" });
  });

  it.each(["UserPromptSubmit", "PostToolBatch"])("keeps a wait after %s, even during its mail reply", async (event) => {
    const h = await setup(claude, false);
    h.program("blocked", 110, { ...root, reason: "permission" });
    h.emit(event, 120, true);
    h.emit("SessionStart", 130, false, { source: "startup" });
    h.resolve(true);
    await flush();
    expect(h.activity()).toEqual({ state: "waiting", since: 110, reason: "permission" });
  });

  it("leaves a hook's permission in place across an ordinary startup and a repeated terminal report", async () => {
    const h = await setup(claude, false);
    h.emit("Notification", 110);
    h.emit("SessionStart", 120, false, { source: "startup" });
    h.program("blocked", 125, { ...root, reason: "permission" });
    h.emit("SessionStart", 130, false, { source: "startup" });
    expect(h.activity()).toEqual({ state: "waiting", since: 110, reason: "permission" });
  });

  it("requires the same terminal and the conversation bound while the startup hook awaits its reply", async () => {
    const h = await setup(claude, false);
    h.program("blocked", 110, { ...root, reason: "permission" });
    h.emit("SessionStart", 115, false, { source: "startup", session_id: null });
    expect(h.activity()?.state).toBe("waiting");
    h.emit("SessionStart", 120, false, { source: "startup" }, 8);
    expect(h.activity()?.state).toBe("waiting");
    h.emit("SessionStart", 130, true, { source: "startup" });
    h.bind("other");
    h.resolve(true);
    await flush();
    expect(h.activity()?.state).toBe("waiting");
    h.emit("SessionStart", 140, false, { source: "startup", session_id: "other" });
    expect(h.activity()).toEqual({ state: "ready", since: 140 });
  });

  it("keeps a second identical terminal dialog reported while startup awaits its reply", async () => {
    const h = await setup(claude, false);
    h.program("blocked", 110, { ...root, reason: "permission" });
    h.emit("SessionStart", 120, true, { source: "startup" });
    h.program("blocked", 120, { ...root, reason: "permission" });
    h.resolve(true);
    await flush();
    h.press(125);
    expect(h.activity()).toEqual({ state: "waiting", since: 110, reason: "permission" });
    h.rebind();
    h.emit("SessionStart", 140, false, { source: "startup" });
    expect(h.activity()?.state).toBe("waiting");
  });

  it("reports a bare session, including dialogs, Esc and errors, without invoking hook replies", async () => {
    const h = await setup(claude, false);
    h.program("idle", 100, root);
    expect(h.activity()?.state).toBe("ready");
    h.program("working", 110, root);
    h.program("blocked", 120, { ...root, reason: "question" });
    expect(h.activity()).toEqual({ state: "waiting", since: 120, reason: "question" });
    h.program("working", 130, root);
    expect(h.activity()).toEqual({ state: "working", since: 130 });
    h.program("idle", 140, root);
    expect(h.activity()).toMatchObject({ state: "done", interrupted: true });
    h.program("working", 150, root);
    h.program("error", 160, root);
    h.program("idle", 170, root);
    expect(h.activity()).toMatchObject({ state: "failed", at: 160 });
    h.program("working", 180, root);
    h.program("done", 190, root);
    expect(h.activity()).toEqual({ state: "done", at: 190, interrupted: false });
    expect(h.reply).not.toHaveBeenCalled();
  });

  it("keeps /goal running through Stop and ignores named tasks while waiting for permission", async () => {
    const h = await setup(claude, false);
    h.program("working", 110, root);
    h.emit("UserPromptSubmit", 120, false, { prompt_id: "p" });
    h.emit("Stop", 130);
    h.program("working", 140, root);
    expect(h.activity()).toEqual({ state: "working", since: 110 });
    h.program("blocked", 150, { ...root, reason: "permission" });
    h.emit("PostToolUse", 160);
    h.program("clear", 170, { app: null, id: "job" });
    expect(h.activity()).toMatchObject({ state: "waiting", reason: "permission" });
    h.program("working", 180, root);
    h.emit("Stop", 190);
    h.program("done", 200, root);
    h.emit("KeepDeckTurnComplete", 210);
    expect(h.activity()).toEqual({ state: "done", at: 200, interrupted: false });
    expect(h.states.filter((s) => s === "done")).toHaveLength(1);
  });

  it("keeps the terminal's dialog and its answer across delayed permission reminders", async () => {
    const h = await setup(claude, false);
    h.bind("s1");
    h.emit("UserPromptSubmit", 100, false, { prompt_id: "one" });
    h.program("blocked", 110, { ...root, reason: "question" });
    h.emit("Notification", 6700, false, { prompt_id: "one", permission_mode: "plan" });
    expect(h.activity()).toEqual({ state: "waiting", since: 110, reason: "question" });
    expect(h.tracker.getSnapshot().modes.get("pane")).toBe("ask");
    h.program("blocked", 6800, { ...root, reason: "permission" });
    h.program("working", 6900, root);
    h.emit("Notification", 7000, false, { prompt_id: "one" });
    expect(h.activity()).toEqual({ state: "working", since: 6900 });
    h.program("done", 7100, root);
    h.emit("Notification", 7200);
    expect(h.activity()).toEqual({ state: "done", at: 7100, interrupted: false });
    h.program("working", 7300, root);
    h.emit("UserPromptSubmit", 7400, false, { prompt_id: "two" });
    h.emit("Notification", 7500, false, { prompt_id: "two" });
    expect(h.activity()).toEqual({ state: "working", since: 7300 });
  });

  it.each(["blocked", "working"])("settles a %s turn when the terminal returns idle after a root clear", async (phase) => {
    const h = await setup(claude);
    h.program(phase, 110, { ...root, reason: phase === "blocked" ? "question" : null });
    h.program("clear", 120, { app: null });
    expect(h.activity()?.state).toBe(phase === "blocked" ? "waiting" : "working");
    h.program("idle", 130, root);
    expect(h.activity()).toEqual({ state: "done", at: 130, interrupted: true });
  });

  it("keeps a submitted prompt live when a startup idle arrives before its first working root", async () => {
    const h = await setup(claude, false);
    h.bind("s1");
    h.emit("UserPromptSubmit", 110, false, { prompt_id: "one" });
    h.program("idle", 120, root);
    expect(h.activity()).toEqual({ state: "working", since: 110 });
    h.emit("Notification", 130, false, { prompt_id: "one" });
    expect(h.activity()?.state).toBe("waiting");
  });

  it("preserves the foreground answer behind a running subagent when idle is the first root", async () => {
    const h = await setup(claude);
    h.emit("SubagentStart", 110, false, { agent_id: "child" });
    h.emit("Stop", 120);
    h.emit("KeepDeckTurnComplete", 130);
    h.program("idle", 140, root);
    expect(h.activity()?.state).toBe("working");
    h.emit("SubagentStop", 150, false, { agent_id: "child" });
    expect(h.activity()).toEqual({ state: "done", at: 150, interrupted: false });
  });

  it.each(["clear", "fell"])("uses hooks after %s and accepts the same root when available again", async (loss) => {
    const h = await setup(claude);
    h.program("working", 110, root);
    h.fell(8);
    h.program("clear", 120, { app: null, id: "job" });
    h.emit("Notification", 130);
    expect(h.activity()?.state).toBe("working");
    if (loss === "clear") h.program("clear", 140, { app: null });
    else h.fell();
    h.emit("Notification", 150);
    expect(h.activity()).toMatchObject({ state: "waiting", reason: "permission" });
    if (loss === "fell") h.restart();
    h.program("working", 160, root);
    h.emit("Notification", 170);
    expect(h.activity()).toEqual({ state: "working", since: 160 });
    h.restart();
    h.program("working", 180, { ...root, session: 9 });
    h.emit("Notification", 190);
    expect(h.activity()?.state).toBe("waiting");
    h.program("idle", 200, root);
    expect(h.activity()?.state).toBe("done");
  });

  it.each(["idle", "done", "stale dialog"])("requires the new prompt's reminder after %s without another root", async (last) => {
    const h = await setup(claude, false);
    h.bind("s1");
    if (last === "idle") {
      h.program("idle", 100, root);
    } else {
      h.emit("UserPromptSubmit", 100, false, { prompt_id: "old" });
      h.program("blocked", 110, { ...root, reason: "question" });
      if (last === "done") h.program("done", 120, root);
      else {
        h.emit("Stop", 120, false, { background_tasks: [], prompt_id: "old" });
        h.emit("KeepDeckTurnComplete", 130);
        h.emit("KeepDeckPromptAccepted", 135);
      }
    }
    h.emit("UserPromptSubmit", 140, false, { prompt_id: "new" });
    h.emit("Notification", 150, false, { prompt_id: "old" });
    h.emit("Notification", 160);
    expect(h.activity()?.state).toBe("working");
    h.emit("Notification", 170, false, { prompt_id: "new" });
    expect(h.activity()?.state).toBe("waiting");
    h.press(180);
    expect(h.activity()?.state).toBe("working");
    h.rebind();
    expect(h.activity()?.state).not.toBe("waiting");
  });

  it("preserves background work and hands completion back to hooks on a root clear", async () => {
    const h = await setup(claude);
    h.program("working", 110, root);
    h.emit("Stop", 120, false, { background_tasks: [{ type: "shell", status: "running" }] });
    h.program("working", 130, root);
    h.emit("KeepDeckTurnComplete", 140);
    expect(h.activity()?.state).toBe("working");
    expect(h.states).not.toContain("done");
    h.emit("UserPromptSubmit", 145);
    h.program("clear", 150, { app: null });
    h.emit("Stop", 160, false, { background_tasks: [] });
    h.emit("KeepDeckTurnComplete", 170);
    expect(h.activity()).toEqual({ state: "done", at: 170, interrupted: false });
  });

  it("uses a confirmed fallback result if the terminal withdraws before issuing a verdict", async () => {
    const h = await setup(claude);
    h.program("working", 110, root);
    h.emit("Stop", 120);
    h.emit("KeepDeckTurnComplete", 130);
    expect(h.activity()?.state).toBe("working");
    h.program("clear", 140, { app: null });
    expect(h.activity()).toEqual({ state: "done", at: 130, interrupted: false });
    h.program("blocked", 160, { ...root, reason: "question" });
    h.emit("UserPromptSubmit", 170);
    h.emit("Notification", 180);
    expect(h.activity()).toEqual({ state: "waiting", since: 160, reason: "question" });
  });
});

describe("Kimi terminal lifecycle", () => {
  const kimi = {
    agent: "kimi", version: "2.10.1",
    status: {
      program: kimiProgram, normalize: normalizeKimiStatus, attribute: attributeKimiEvent,
      mail: { channels: KIMI_MAIL_CHANNELS, render: renderKimiMail },
    },
  };
  const root = { app: "kimi-code" };
  const session = async () => {
    const h = await setup(kimi, false);
    const wire = (...records: Record<string, unknown>[]) => h.tracker.report("pane", {
      agent: "kimi", kind: "store.batch", records: records.map((r) => ({ agentId: "main", ...r })),
    });
    return { ...h, wire };
  };

  it("tells a new conversation its role at the start, and leaves the task to the first prompt", async () => {
    const h = await session();
    h.send();
    h.rebind();
    h.manager.announce("pane", "team", "You are impl-1");
    h.emit("SessionStart", 110, true, { source: "startup" });
    h.resolve(true);
    await flush();
    h.emit("UserPromptSubmit", 120, true);
    await flush();
    const [start, prompt] = h.reply.mock.calls.map(([, , body]) => JSON.parse(body));
    expect(start.hookSpecificOutput.hookEventName).toBe("SessionStart");
    expect(start.hookSpecificOutput.additionalContext).toContain("You are impl-1");
    expect(start.hookSpecificOutput.additionalContext).not.toContain("Check the parser");
    expect(prompt.message).toContain("Check the parser");
    // Said once: the prompt does not repeat what the start already carried.
    expect(prompt.message).not.toContain("You are impl-1");
  });

  it("can finish and reopen foreground work on OSC alone, even two milliseconds later", async () => {
    const h = await session();
    h.program("idle", 100, root);
    expect(h.activity()?.state).toBe("ready");
    h.program("working", 110, root);
    h.program("working", 120, root);
    h.program("done", 130, { ...root, id: "agent" });
    expect(h.activity()).toEqual({ state: "working", since: 110 });
    h.program("done", 200, root);
    expect(h.activity()?.state).toBe("done");
    h.program("working", 202, root);
    expect(h.activity()).toEqual({ state: "working", since: 202 });
    h.program("idle", 250, root);
    expect(h.activity()).toEqual({ state: "done", at: 250, interrupted: true });
    h.program("working", 300, root);
    h.program("error", 320, root);
    h.program("idle", 330, root);
    expect(h.activity()?.state).toBe("failed");
  });

  it("holds the terminal result between goal turns, then accepts the final wire ending", async () => {
    const h = await session();
    h.program("working", 100, root);
    h.emit("UserPromptSubmit", 120);
    h.wire({ type: "goal.create", time: 90 }, { type: "turn.prompt", time: 95 });
    h.program("done", 200, root);
    h.program("working", 202, root);
    h.wire({ type: "turn.ended", time: 198, reason: "completed", continuation: "none" });
    h.wire({ type: "turn.prompt", time: 201 });
    h.program("done", 450, root);
    expect(h.activity()?.state).toBe("working");
    h.wire({ type: "goal.update", time: 400, status: "complete" }, { type: "goal.clear", time: 401 },
      { type: "turn.ended", time: 440, reason: "completed" });
    expect(h.activity()).toEqual({ state: "done", at: 440, interrupted: false });
    expect(h.states.filter((s) => s === "done")).toHaveLength(1);
  });

  it("keeps a detached process visible when the main wire arrives after OSC done", async () => {
    const h = await session();
    h.program("working", 100, root);
    h.program("done", 200, root);
    const task = { "info.detached": true, "info.taskId": "process" };
    h.wire({ type: "turn.prompt", time: 110 }, { type: "task.started", time: 130, ...task },
      { type: "turn.ended", time: 195, reason: "completed", continuation: "background" });
    expect(h.activity()?.state).toBe("working");
    h.program("working", 320, root);
    h.wire({ type: "task.terminated", time: 300, ...task }, { type: "turn.prompt", time: 305 });
    expect(h.activity()?.state).toBe("working");
    h.program("done", 500, root);
    expect(h.activity()).toEqual({ state: "done", at: 500, interrupted: false });
  });

  it("keeps delayed question calls and endings from overruling the current terminal phase", async () => {
    const h = await session();
    h.program("working", 100, root);
    h.program("blocked", 140, { ...root, reason: "question" });
    expect(h.activity()).toMatchObject({ state: "waiting", reason: "question" });
    h.program("working", 180, root);
    h.wire({ type: "context.append_loop_event", time: 130, "event.type": "tool.call",
      "event.name": "AskUserQuestion", "event.toolCallId": "q" });
    expect(h.activity()).toEqual({ state: "working", since: 180 });
    h.program("done", 200, root);
    h.program("working", 210, root);
    h.wire({ type: "turn.ended", time: 195, reason: "completed" });
    h.program("blocked", 220, { ...root, reason: "permission" });
    expect(h.activity()).toMatchObject({ state: "waiting", reason: "permission" });
    h.program("clear", 225, { app: null });
    h.emit("PermissionResult", 230, false, { agent_id: "main" });
    h.wire({ type: "turn.ended", time: 240, reason: "completed" });
    expect(h.activity()?.state).toBe("done");
  });

  it("keeps waiting while another approval is open: kimi reports the root blocked once for all of them", async () => {
    const h = await session();
    const main = { agent_id: "main" };
    h.program("working", 100, root);
    h.program("blocked", 140, { ...root, reason: "permission" });
    h.emit("PermissionRequest", 150, false, main);
    h.emit("PermissionRequest", 151, false, main);
    h.press(200);
    expect(h.activity()).toMatchObject({ state: "waiting", reason: "permission" });
    h.emit("PermissionResult", 210, false, main);
    expect(h.activity()).toMatchObject({ state: "waiting", reason: "permission" });
    h.press(300);
    h.program("working", 301, root);
    h.emit("PermissionResult", 310, false, main);
    expect(h.activity()).toEqual({ state: "working", since: 301 });
  });
});

describe("Codex terminal lifecycle", () => {
  const codex = {
    agent: "codex", status: present(activateCodex(null).status, "registered Codex status"), version: "0.177.4",
  };

  it("keeps the active PTY record when /new binds after /goal starts, without replaying a result", async () => {
    const h = await setup(codex);
    h.emit("Stop", 110);
    h.program("working", 120);
    h.emit("SessionStart", 125);
    h.rebind();
    h.emit("PreModelRequest", 130, false, { kind: "sampling" });
    h.emit("Stop", 140);
    expect(h.activity()?.state).toBe("working");
    h.program("done", 150);
    expect(h.activity()?.state).toBe("done");
    // A conversation picked at the prompt leaves the pane there, and the
    // ended turn's result behind.
    h.rebind();
    expect(h.activity()?.state).toBe("ready");
  });

  it("announces once across automatic /goal turns and delivers mail at the intermediate Stop", async () => {
    const h = await setup(codex, false);
    let before = h.activity();
    const announcements: string[] = [];
    h.tracker.subscribe(() => {
      const after = h.activity();
      if (after && activityTransition(before, after) === "announce") announcements.push(after.state);
      before = after;
    });
    h.program("idle", 110);
    h.program("working", 120);
    h.emit("PreModelRequest", 130, false, { kind: "sampling", turn_id: "one" });
    h.emit("Stop", 140, false, { turn_id: "one" });
    h.emit("PreModelRequest", 150, false, { kind: "sampling", turn_id: "two" });
    h.emit("PostToolUse", 160);
    h.send();
    h.emit("Stop", 170, true, { turn_id: "two" });
    expect(h.reply).toHaveBeenCalledOnce();
    h.resolve(true);
    await flush();
    expect(h.manager.waiting("pane")).toBe(0);
    expect(h.activity()).toEqual({ state: "working", since: 120 });
    expect(announcements).toEqual([]);
    h.emit("Stop", 180, false, { turn_id: "two", stop_hook_active: true });
    h.program("done", 190);
    h.program("idle", 200);
    expect(h.activity()).toEqual({ state: "done", at: 190, interrupted: false });
    expect(announcements).toEqual(["done"]);
  });

  it("waits for approval by the terminal's word alone, and hands mail over once the prompt is gone", async () => {
    const h = await setup(codex);
    h.program("working", 110);
    // Codex's own reviewer decides, and may refuse: no tool then completes.
    h.emit("PermissionRequest", 120);
    h.emit("PreModelRequest", 130, false, { kind: "sampling", turn_id: "one" });
    expect(h.states).toEqual([]);
    h.emit("PermissionRequest", 140);
    h.program("blocked", 150, { reason: "permission" });
    h.send();
    // A tool that ran beside the one asked about, and a message sent earlier.
    h.emit("PostToolUse", 160, true);
    h.emit("UserPromptSubmit", 170);
    h.press(180);
    expect(h.activity()).toEqual({ state: "waiting", since: 150, reason: "permission" });
    expect(h.manager.waiting("pane")).toBe(1);
    h.program("working", 190);
    h.emit("PostToolUse", 200, true);
    expect(h.reply.mock.calls.map((call) => call[2])).toEqual(["", expect.stringContaining("Check the parser")]);
    expect(h.states).toEqual(["waiting", "working"]);
  });

  it.each([
    ["an empty side chat", ["working", "idle"] as const],
    ["a side chat that finished", ["working", "done"] as const],
    ["one whose result was seen", ["working", "done", "idle"] as const],
  ])("shows an approval though the terminal never said working: after %s", async (_, before) => {
    // On Codex 0.180.0 an empty /side reports idle and a finished one
    // reports done. Returning to the parent can go straight to blocked.
    const h = await setup(codex, false);
    before.forEach((state, index) => h.program(state, 110 + index * 10));
    h.states.length = 0;
    h.program("blocked", 150, { reason: "permission" });
    expect(h.activity()).toEqual({ state: "waiting", since: 150, reason: "permission" });
    h.program("working", 170);
    h.program("done", 180);
    expect(h.states).toEqual(["waiting", "working", "done"]);
  });

  it.each(["permission", "question"])("ends a %s wait that closed while an editor held the terminal", async (reason) => {
    const h = await setup(codex, false);
    h.program("working", 110);
    h.program("done", 120);
    h.program("blocked", 130, { reason });
    h.program("clear", 140, { app: null });
    expect(h.activity()).toMatchObject({ state: "waiting", reason });
    h.program("working", 150);
    expect(h.activity()).toEqual({ state: "working", since: 150 });
  });

  it("keeps the result of a second turn after a provisional Stop", async () => {
    const h = await setup(codex);
    h.program("working", 110);
    h.emit("Stop", 120);
    h.emit("Interrupt", 130);
    h.program("idle", 140);
    expect(h.activity()).toEqual({ state: "done", at: 130, interrupted: true });
    h.program("working", 150);
    h.emit("Stop", 160);
    h.program("error", 170);
    h.program("idle", 180);
    expect(h.activity()).toMatchObject({ state: "failed", at: 170 });
  });

  it("follows a chat without hook reports, independently of startup dialogs", async () => {
    const h = await setup(codex, false);
    h.program("working", 110);
    h.program("blocked", 120, { id: "startup/trust", reason: "permission" });
    h.program("clear", 130, { app: null, id: "startup/trust" });
    expect(h.activity()).toEqual({ state: "working", since: 110 });
    h.program("blocked", 140, { reason: "question" });
    expect(h.activity()).toMatchObject({ state: "waiting", reason: "question" });
    h.program("working", 150);
    expect(h.activity()).toEqual({ state: "working", since: 150 });
    h.program("idle", 160);
    expect(h.activity()).toEqual({ state: "done", at: 160, interrupted: true });
  });

  it("falls back to sampling and Stop without a chat record, including after handoff", async () => {
    const h = await setup(codex, false);
    const sample = { kind: "sampling", turn_id: "one" };
    h.emit("PreModelRequest", 110, false, { ...sample, agent_id: "child" });
    h.emit("PreModelRequest", 120, false, { kind: "background_compaction" });
    expect(h.states).toEqual([]);
    h.emit("PreModelRequest", 130, false, sample);
    h.emit("PreModelRequest", 140, false, { ...sample, attempt_number: 2 });
    expect(h.activity()).toEqual({ state: "working", since: 130 });
    h.emit("Stop", 150);
    expect(h.activity()?.state).toBe("done");
    h.program("working", 160);
    h.program("clear", 170, { app: null });
    expect(h.activity()?.state).toBe("working");
    h.emit("Stop", 180);
    expect(h.activity()).toEqual({ state: "done", at: 180, interrupted: false });
  });
});

describe("verified status → mail handover → delivered hook reply", () => {
  it.each(dialects)("$agent $version: continuation never announces completion", async (dialect) => {
    const h = await setup(dialect);
    h.send();
    h.emit("Stop", 200, true);
    expect(h.reply).toHaveBeenCalledOnce();
    expect(h.manager.waiting("pane")).toBe(0);
    expect(h.states).toEqual([]);
    expect(h.released).not.toHaveBeenCalled();
    h.resolve(true);
    await flush();
    // Claude is still in the same turn while Stop supplies additional context.
    const claude = dialect.agent === "claude";
    expect(h.activity()).toEqual({ state: "working", since: claude ? 100 : 200 });
    expect(h.states).toEqual(claude ? [] : ["working"]);
    expect(h.released).toHaveBeenCalledOnce();
    h.emit("Stop", 300);
    if (claude) h.emit("KeepDeckTurnComplete", 300);
    expect(h.activity()).toEqual({ state: "done", at: 300, interrupted: false });
  });

  it("a codex subagent neither moves the pane nor takes its mail", async () => {
    // Verified live on codex 0.163.0: a subagent's UserPromptSubmit and
    // PostToolUse reach the pane's reporter with the root's session id; only
    // agent_id tells them apart.
    const h = await setup(dialects[1]);
    h.send();
    const child = { agent_id: "019f-child", agent_type: "default" };
    h.emit("UserPromptSubmit", 200, true, child);
    h.emit("PostToolUse", 220, true, child);
    expect(h.activity()).toEqual({ state: "working", since: 100 });
    // Each ask is answered — with nothing, so its hook does not wait out a
    // timeout — and the message stays queued.
    const bodies = () => h.reply.mock.calls.map((call) => call[2]);
    expect(bodies()).toEqual(["", ""]);
    expect(h.manager.waiting("pane")).toBe(1);
    // The main agent's own boundary still collects it.
    h.emit("PostToolUse", 230, true);
    expect(bodies()[2]).toContain("Check the parser");
    expect(h.manager.waiting("pane")).toBe(0);
  });

  it("uses the Stop preview, not a stale permission wait, for handover", async () => {
    const h = await setup();
    h.emit("Notification", 150);
    h.send();
    h.emit("Stop", 200, true);
    expect(h.manager.waiting("pane")).toBe(0);
    expect(h.activity()?.state).toBe("waiting");
    h.resolve(true);
    await flush();
    expect(h.activity()?.state).toBe("working");
    expect(h.states).not.toContain("done");
  });

  it.each(["lost", "rejected", "empty"])("settles %s delivery without inventing continuation", async (outcome) => {
    const h = await setup();
    if (outcome !== "empty") h.send();
    h.emit("Stop", 200, true);
    if (outcome === "rejected") h.reject(new Error("connection lost"));
    else h.resolve(outcome === "empty");
    await flush();
    expect(h.activity()).toEqual({ state: "working", since: 100 });
    expect(h.released).toHaveBeenCalledOnce();
    h.emit("KeepDeckTurnComplete", 201);
    expect(h.activity()).toEqual({ state: "done", at: 201, interrupted: false });
    expect(h.manager.waiting("pane")).toBe(outcome === "empty" ? 0 : 1);
    expect(h.released).toHaveBeenCalledTimes(2);
  });

  it.each(["new-turn", "restart", "dispose", "death"])("ignores an old reply after %s", async (race) => {
    const h = await setup();
    h.send();
    h.emit("Stop", 200, true);
    if (race === "restart") h.tracker.clear("pane");
    if (race === "new-turn" || race === "restart") h.emit("UserPromptSubmit", 300);
    if (race === "dispose") h.channel.dispose();
    if (race === "death") h.die();
    const before = h.tracker.getSnapshot();
    h.resolve(true);
    await flush();
    expect(h.tracker.getSnapshot()).toBe(before);
  });
});
