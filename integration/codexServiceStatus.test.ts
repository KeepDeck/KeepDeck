import { expect, it, vi } from "vitest";
import { attributeCodexEvent, normalizeCodexProgram, normalizeCodexStatus } from "../plugins/codex/src/status";
import { createAgentStatusChannel, type PaneKeyPort } from "../src/app/agentStatusChannel";
import { createAgentStatusTracker } from "../src/app/agentStatusTracker";
import { createDeckActions } from "../src/app/deckActions";
import { createDeckStore } from "../src/app/deckStore";
import { initActivityNotifications } from "../src/app/notificationProducers";
import { createPaneAttribution } from "../src/app/paneAttribution";
import { seatOnRoot } from "../src/domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../src/domain/workspaceInstance";
import type { BridgeReport } from "../src/ipc/bridgeReport";
import type { TerminalFact } from "../src/ipc/generated/terminal/TerminalFact";
import { onAgentStatus } from "../src/ipc/status";

const notify = vi.hoisted(() => vi.fn());
vi.mock("../src/app/notificationCenter", () => ({ notify }));
vi.mock("../src/app/settingsManager", () => ({ getSettings: vi.fn() }));
vi.mock("../src/app/updateManager", () => ({ subscribeUpdates: vi.fn(), getUpdateState: vi.fn() }));
vi.mock("../src/ipc/status", () => ({ onAgentStatus: vi.fn() }));

/** Replay both wires through admission, the Codex decoder and the notification center. */
function launch() {
  let hear!: (report: BridgeReport) => void;
  let tell!: (fact: TerminalFact) => void;
  let key!: Parameters<PaneKeyPort["subscribe"]>[0];
  let bound!: () => void;
  let rebound!: (pane: string) => void;
  vi.mocked(onAgentStatus).mockImplementation(async (handler) => {
    hear = handler;
    return () => {};
  });
  const session = (id: string) => ({ id, boundAt: "2026-12-29T00:00:00Z" });
  const deck = createDeckStore();
  const actions = createDeckActions(deck);
  actions.createWorkspace(seatOnRoot({
    id: "ws", instance: createWorkspaceInstance(), name: "Alpha", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null,
    panes: [{ id: "p", agentType: "codex", session: session("main") }],
  }));
  const status = {
    attribute: attributeCodexEvent, normalize: normalizeCodexStatus,
    program: { app: "codex", normalize: normalizeCodexProgram },
  };
  const slot = () => ({ kind: "live" as const, session: 7 });
  const tracker = createAgentStatusTracker();
  const mail = vi.fn();
  const attribution = createPaneAttribution({
    workspaces: () => deck.getSnapshot().workspaces, slot, reports: () => true, swapSources: () => [],
  });
  attribution.recordBinding("p", "42");
  createAgentStatusChannel(deck, {
    list: () => [{ entry: { id: "codex", status } }], subscribe: () => () => {},
  }, tracker, {
    state: slot, paneOf: () => "p", canReport: () => true, subscribe: () => () => {},
    onBound(fn) {
      bound = () => fn({ paneId: "p", sessionId: "next", terminalId: 7 });
      return () => {};
    },
    onSessionBegan(fn) { rebound = fn; return () => {}; },
  }, attribution, { subscribe(fn) { key = fn; return () => {}; } }, mail, undefined,
  { subscribe(fn) { tell = fn; return () => {}; } });
  notify.mockClear();
  initActivityNotifications(tracker, () => ({
    workspaces: deck.getSnapshot().workspaces,
    agents: [{ id: "codex", label: "Codex", command: "codex", features: [], installed: true, path: null }],
  }));
  return {
    service(approval: boolean, conversation = "main", terminalId = 7, reporter = "42", active: boolean | null = true) {
      hear({ paneId: "p", terminalId, reporter, payload: {
        agent: "codex", kind: "service.status", session: conversation, active, attention: approval ? "permission" : null,
      } });
      expect(mail).not.toHaveBeenCalled();
    },
    osc(state: string, reason = "permission") {
      tell({ kind: "programStatus", session: 7, app: "codex", state, id: null, progress: null,
        reason: state === "blocked" ? reason : null });
    },
    ask() {
      hear({ paneId: "p", terminalId: 7, reporter: "42", payload: { agent: "codex", event: {
        session_id: "main", hook_event_name: "PostToolUse", tool_name: "request_user_input_async",
        turn_id: "t", tool_use_id: "one", tool_input: { questions: [{ title: "Which one?" }] },
      } } });
      mail.mockClear();
    },
    replace() {
      tracker.sessionChanged("p");
      rebound("p");
      actions.setPaneSession("ws", "p", session("next"));
      bound();
    },
    type: () => key("p", { kind: "key", navigation: false }),
    activity: () => tracker.getSnapshot().panes.get("p"),
    waiting: () => tracker.getSnapshot().serviceApprovals?.has("p") ?? false,
    exit: () => tracker.clear("p"),
  };
}

it("announces a hidden approval without changing the displayed activity or taking mail", () => {
  const h = launch();
  h.osc("working");
  h.service(false);
  h.osc("idle");
  h.service(true);
  expect(h.activity()?.state).toBe("working");
  expect(notify).toHaveBeenCalledWith(expect.objectContaining({ title: "Codex 1 — needs approval" }));
  h.type();
  h.osc("working");
  h.osc("done");
  h.osc("blocked");
  expect(h.activity()).toMatchObject({ state: "waiting", reason: "permission" });
  expect(notify).toHaveBeenCalledTimes(1);
  h.osc("working");
  h.service(false);
  h.service(true);
  expect(notify).toHaveBeenCalledTimes(2);
});

it.each([true, false])("merges the same prompt in either order (service first %s)", (first) => {
  const h = launch();
  h.osc("working");
  h.service(false);
  if (first) h.service(true);
  h.osc("blocked");
  h.service(true);
  h.osc("idle");
  h.osc("blocked");
  h.service(false);
  h.osc("working");
  expect(notify).toHaveBeenCalledTimes(1);
  expect(h.activity()?.state).toBe("working");
});

it("rejects foreign reports and releases an alert on disconnect, /new and exit", () => {
  const h = launch();
  h.service(true, "other");
  h.service(true, "main", 6);
  h.service(true, "main", 7, "8");
  h.service(false);
  expect(notify).not.toHaveBeenCalled();
  h.service(true);
  h.service(false, "main", 7, "42", null);
  expect(h.waiting()).toBe(false);
  h.service(true);
  h.replace();
  h.service(true);
  expect(h.waiting()).toBe(false);
  h.service(true, "next");
  expect(h.waiting()).toBe(true);
  expect(notify).toHaveBeenCalledTimes(3);
  h.exit();
  expect(h.waiting()).toBe(false);
});

it("retains a new conversation's first report until its binding arrives", () => {
  const h = launch();
  h.osc("working");
  h.service(true, "next");
  expect(notify).not.toHaveBeenCalled();
  h.replace();
  expect(notify).toHaveBeenCalledTimes(1);
  h.osc("idle");
  h.osc("working");
  h.osc("done");
  expect(h.activity()?.state).toBe("working");
  h.osc("blocked");
  expect(notify).toHaveBeenCalledTimes(1);
});

it("does not replay a request answered before binding", () => {
  const h = launch();
  h.service(true, "next");
  h.service(false, "next");
  h.replace();
  expect(notify).not.toHaveBeenCalled();
});

it.each([true, false])("merges an MCP form classified as a question by the terminal (service first %s)", (first) => {
  const h = launch();
  h.osc("working");
  if (first) h.service(true);
  h.osc("blocked", "question");
  if (!first) h.service(true);
  expect(h.activity()).toMatchObject({ state: "waiting", reason: "question" });
  expect(notify).toHaveBeenCalledTimes(1);
});

it("keeps a hook's asynchronous question independent of a service approval", () => {
  const h = launch();
  h.osc("working");
  h.service(false);
  h.ask();
  h.osc("idle");
  h.service(true);
  expect(h.activity()).toMatchObject({ state: "waiting", reason: "question" });
  expect(notify).toHaveBeenCalledTimes(2);
  expect(notify).toHaveBeenLastCalledWith(expect.objectContaining({ title: "Codex 1 — needs approval" }));
});
