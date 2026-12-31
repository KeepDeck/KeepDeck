import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { asNonEmptyString, isJsonRecord, type AgentModel, type UsageCall } from "@keepdeck/plugin-api";
import type { BridgeReport } from "../ipc/bridgeReport";
import { onAgentReport } from "../ipc/agentReport";
import { deckState, workspace } from "../domain/deck/reducer.testSupport";
import { createDeckActions } from "./deckActions";
import { createDeckStore, type DeckStore } from "./deckStore";
import { createPaneAttribution } from "./paneAttribution";
import { createPaneModels, type PaneModels } from "./paneModels";
import { createPaneUsage, type PaneUsageStore } from "./paneUsage";
import { createAgentReportsLane } from "./usageChannelReports";

vi.mock("../ipc/agentReport", () => ({ onAgentReport: vi.fn() }));
vi.mock("../ipc/log", () => ({ log: { debug: vi.fn(), warn: vi.fn(), info: vi.fn() } }));

const call: UsageCall = {
  id: "c-1",
  at: 5,
  provider: "openai",
  model: "gpt-6.1-sol",
  tokens: { input: 1, cacheRead: 0, cacheWrite: 0, output: 1 },
};

const model: AgentModel = {
  normalize(report) {
    const { of, runs } = isJsonRecord(report) ? report : {};
    const [sessionId, id] = [asNonEmptyString(of), asNonEmptyString(runs)];
    return sessionId && id ? { sessionId, choice: { id } } : null;
  },
};

let hear: (report: BridgeReport) => void;
let deck: DeckStore;
let usage: PaneUsageStore;
let models: PaneModels;
const measured = vi.fn();
const book = vi.fn();
const heard = vi.fn();

beforeEach(() => {
  for (const door of [measured, book, heard]) door.mockReset();
  vi.mocked(onAgentReport).mockImplementation(async (listener) => {
    hear = listener;
    return () => {};
  });
  deck = createDeckStore(deckState({ workspaces: [workspace("ws-1", ["pane-1"])], activeId: "ws-1" }));
  usage = createPaneUsage();
  usage.registerNormalizer("codex", (payload, at) =>
    isJsonRecord(payload) && payload.used === true
      ? {
          account: null,
          pane: { agent: "codex", reportedAt: at, context: { usedPct: 20, usedTokens: 53_000 } },
          calls: [call],
        }
      : null,
  );
  models = createPaneModels(createDeckActions(deck).conversationRan);
  const attribution = createPaneAttribution({ workspaces: () => [], reports: () => true, swapSources: () => [] });
  vi.spyOn(attribution, "admitsReport").mockReturnValue(true);
  createAgentReportsLane(
    {
      deck,
      attribution,
      bindings: { subscribe: () => () => {} },
      declarations: { current: () => new Map(), subscribe: () => () => {} },
      usage,
      limits: { claim: () => {}, anew: () => {} },
      tailOf: () => undefined,
      companionOf: () => undefined,
    },
    models,
    { measured, modelOf: () => model, book, link: () => {}, heard, restored: () => {} },
  );
});

describe("whose context and model a report tells of", () => {
  it("is the main conversation's now, never a subagent's or a replay's, whose calls still count", () => {
    const payload = { agent: "codex", session: "s-1", used: true, of: "s-1", runs: "alpha" };
    for (const other of [{ subagent: true }, { catchUp: true }]) {
      hear({ paneId: "pane-1", terminalId: 7, payload: { ...payload, ...other } });
    }
    expect(measured).not.toHaveBeenCalled();
    expect(models.last("pane-1", 7, "s-1")).toBeUndefined();
    expect(book.mock.calls).toEqual([["pane-1", [call], "s-1"], ["pane-1", [call], "s-1"]]);
    hear({ paneId: "pane-1", terminalId: 7, payload });
    expect(measured.mock.calls).toEqual([["pane-1", 7, "s-1", 53_000]]);
    expect(models.last("pane-1", 7, "s-1")?.choice).toEqual({ id: "alpha" });
  });
});

describe("what a conversation runs on", () => {
  const at = (minute: number) => `2026-12-31T09:${String(minute).padStart(2, "0")}:00.000Z`;
  beforeEach(() => vi.useFakeTimers({ toFake: ["Date"] }));
  afterEach(() => vi.useRealTimers());

  const say = (minute: number, terminalId: number, of: string, runs: string) => {
    vi.setSystemTime(at(minute));
    hear({ paneId: "pane-1", terminalId, payload: { agent: "codex", of, runs } });
  };
  /** As the session lane does it: the deck first, then who follows it. */
  const bind = (terminalId: number, sessionId: string) => {
    createDeckActions(deck).setPaneSession("ws-1", "pane-1", { id: sessionId, boundAt: at(0) });
    models.bound({ paneId: "pane-1", terminalId, sessionId });
  };
  const written = () =>
    deck.getSnapshot().journal.tail.flatMap((event) => (event.e === "ran" ? [[event.sessionId, event.choice.id, event.at]] : []));

  it("reaches the journal once, dated when it was received, however the pane moves between conversations, and is no usage", () => {
    const before = usage.getSnapshot();
    bind(7, "s-a");
    say(1, 7, "s-a", "alpha");
    say(2, 7, "s-b", "beta");
    expect(written()).toEqual([["s-a", "alpha", at(1)]]);
    bind(7, "s-b");
    bind(7, "s-b");
    const all = [["s-a", "alpha", at(1)], ["s-b", "beta", at(2)]];
    expect(written()).toEqual(all);
    // Back in the first one, which has said nothing new.
    bind(7, "s-a");
    expect(written()).toEqual(all);
    expect(models.last("pane-1", 7, "s-a")).toEqual({ choice: { id: "alpha" }, observedAt: at(1) });
    expect(usage.getSnapshot()).toBe(before);
    expect(heard).not.toHaveBeenCalled();
  });

  it("waits for the terminal's own binding, a new one's or the next after none, and keeps nothing of an old terminal", () => {
    bind(7, "s-a");
    say(1, 7, "s-a", "alpha");
    // A resume leaves the pane its session, and the new process speaks first.
    say(3, 8, "s-a", "beta");
    expect(models.last("pane-1", 7, "s-a")).toBeUndefined();
    expect(written()).toHaveLength(1);
    bind(8, "s-a");
    const both = [["s-a", "alpha", at(1)], ["s-a", "beta", at(3)]];
    expect(written()).toEqual(both);
    // The agent is in no conversation, and a late word comes.
    createDeckActions(deck).resetPaneSession("ws-1", "pane-1");
    models.unbound("pane-1");
    say(4, 8, "s-a", "gamma");
    expect(written()).toEqual(both);
    bind(8, "s-a");
    expect(written()).toEqual([...both, ["s-a", "gamma", at(4)]]);
  });
});
