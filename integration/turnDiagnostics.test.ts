import { afterEach, expect, it, vi } from "vitest";
import { attributeClaudeEvent, claudeProgram, normalizeClaudeStatus } from "../plugins/claude/src/status";
import { attributeKimiEvent, kimiProgram, normalizeKimiStatus } from "../plugins/kimi/src/status";
import { createAgentStatusChannel } from "../src/app/agentStatusChannel";
import { createAgentStatusTracker } from "../src/app/agentStatusTracker";
import { deckStoreOf } from "../src/app/deckStore.testSupport";
import { createPaneAttribution } from "../src/app/paneAttribution";
import { activityTransition } from "../src/domain/status";
import type { BridgeReport } from "../src/ipc/bridgeReport";
import type { TerminalFact } from "../src/ipc/generated/terminal/TerminalFact";
import { onAgentStatus } from "../src/ipc/status";

vi.mock("../src/ipc/status", () => ({ onAgentStatus: vi.fn() }));
vi.mock("../src/ipc/log", () => ({ log: { info: vi.fn(), warn: vi.fn() } }));

const adapters = {
  kimi: { normalize: normalizeKimiStatus, attribute: attributeKimiEvent, program: kimiProgram },
  claude: { normalize: normalizeClaudeStatus, attribute: attributeClaudeEvent, program: claudeProgram },
};

let dispose: () => void;
afterEach(() => {
  dispose();
  vi.restoreAllMocks();
});

function pane(agent: keyof typeof adapters) {
  let now = 1;
  vi.spyOn(Date, "now").mockImplementation(() => now);
  let hear!: (report: BridgeReport) => void;
  vi.mocked(onAgentStatus).mockImplementation(async (listener) => {
    hear = listener;
    return () => {};
  });
  let tell!: (fact: TerminalFact) => void;
  const status = adapters[agent];
  const deck = deckStoreOf([{ id: "p", agentType: agent, session: { id: "s", boundAt: "2026-12-25T00:00:00Z" } }]);
  const tracker = createAgentStatusTracker();
  const channel = createAgentStatusChannel(deck,
    { list: () => [{ entry: { id: agent, status } }], subscribe: () => () => {} }, tracker,
    { paneOf: (id) => id === 9 ? "p" : null, state: () => ({ kind: "live", session: 9 }), subscribe: () => () => {}, canReport: () => true },
    createPaneAttribution({ workspaces: () => deck.getSnapshot().workspaces, reports: () => true, swapSources: () => [] }),
    { subscribe: () => () => {} }, undefined, undefined,
    { subscribe(listener) { tell = listener; return () => {}; } });
  const activity = () => tracker.getSnapshot().panes.get("p");
  const announce = vi.fn();
  let before = activity();
  const stop = tracker.subscribe(() => {
    const next = activity();
    if (next && activityTransition(before, next) === "announce") announce(next);
    before = next;
  });
  dispose = () => { stop(); channel.dispose(); };
  const emit = (payload: unknown) => hear({ paneId: "p", terminalId: 9, payload });
  return {
    activity, announce,
    osc(state: string, at: number) {
      now = at;
      tell({ kind: "programStatus", session: 9, app: status.program.app, state, id: null, reason: null, progress: null });
    },
    hook(hook_event_name: string, at: number, prompt_id?: string) {
      now = at;
      emit({ agent, event: { hook_event_name, session_id: "s", prompt_id, error: "billing_error" } });
    },
    batch(records: unknown[], reconcile = false) {
      emit({ agent, kind: "store.batch", session: "s", records, reconcile });
    },
  };
}

const prompt = (time: number) => ({ type: "turn.prompt", agentId: "main", time });
const failure = (time: number, code: string) => ({
  type: "turn.ended", agentId: "main", time, reason: "failed", "error.name": code, "error.message": code,
});

it("only refines the current Kimi error even when both wire batches arrive after it", () => {
  const h = pane("kimi");
  h.osc("working", 90);
  h.osc("error", 210);
  h.osc("working", 300);
  h.osc("error", 400);
  const generic = h.activity();
  h.batch([prompt(100), failure(200, "old")]);
  expect(h.activity()).toBe(generic);
  h.batch([prompt(310), failure(390, "provider_error")]);
  expect(h.activity()).toEqual({ state: "failed", error: "provider_error", detail: "provider_error", at: 400 });
  expect(h.announce).toHaveBeenCalledTimes(2);
});

it.each(["live", "reconcile", "split"])("keeps the hook start when OSC follows the wire prompt (%s)", (delivery) => {
  const h = pane("kimi");
  h.hook("UserPromptSubmit", 90);
  h.osc("working", 100);
  expect(h.activity()).toEqual({ state: "working", since: 90 });
  h.osc("error", 300);
  if (delivery === "split") {
    h.batch([prompt(95)], true);
    h.batch([failure(250, "rate_limit")]);
  } else {
    h.batch([prompt(95), failure(250, "rate_limit")], delivery === "reconcile");
  }
  expect(h.activity()).toMatchObject({ state: "failed", error: "rate_limit", at: 300 });
  expect(h.announce).toHaveBeenCalledOnce();
});

it("can refine an error from a complete initial drain without replaying work", () => {
  const h = pane("kimi");
  h.osc("working", 100);
  h.osc("error", 300);
  h.batch([prompt(110), failure(250, "rate_limit")], true);
  expect(h.activity()).toMatchObject({ state: "failed", error: "rate_limit", at: 300 });
  expect(h.announce).toHaveBeenCalledOnce();
});

it.each([false, true])("confirms the first Kimi wire prompt across tail startup with OSC error %s", (osc) => {
  const h = pane("kimi");
  h.hook("UserPromptSubmit", 100);
  if (osc) h.osc("error", 300);
  const prior = h.activity();
  h.batch([prompt(50)], true);
  h.batch([failure(220, "old")]);
  expect(h.activity()).toBe(prior);
  h.batch([prompt(110)], true);
  expect(h.activity()).toBe(prior);
  h.batch([failure(250, "rate_limit")]);
  expect(h.activity()).toMatchObject({ state: "failed", error: "rate_limit", at: osc ? 300 : 250 });
  expect(h.announce).toHaveBeenCalledOnce();
});

it.each([false, true])("matches a numbered Claude prompt with the hook first %s", (first) => {
  const h = pane("claude");
  h.osc("working", 100);
  h.osc("done", 200);
  h.announce.mockClear();
  if (first) h.hook("UserPromptSubmit", 300, "B");
  h.osc("working", 310);
  if (!first) h.hook("UserPromptSubmit", 320, "B");
  h.hook("StopFailure", 330);
  h.hook("StopFailure", 340, "A");
  expect(h.activity()?.state).toBe("working");
  h.hook("StopFailure", 350, "B");
  expect(h.activity()).toEqual({ state: "failed", at: 350, error: "billing_error" });
  expect(h.announce).toHaveBeenCalledOnce();
});
