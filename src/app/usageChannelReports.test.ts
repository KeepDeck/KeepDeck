import { beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageCall } from "@keepdeck/plugin-api";
import type { BridgeReport } from "../ipc/bridgeReport";
import { onAgentReport } from "../ipc/agentReport";
import { createDeckStore } from "./deckStore";
import { createPaneAttribution } from "./paneAttribution";
import { createPaneUsage } from "./paneUsage";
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

describe("whose context and model a report tells of", () => {
  let hear: (report: BridgeReport) => void;
  const measured = vi.fn();
  const ran = vi.fn();
  const book = vi.fn();

  beforeEach(() => {
    measured.mockReset();
    ran.mockReset();
    book.mockReset();
    vi.mocked(onAgentReport).mockImplementation(async (listener) => {
      hear = listener;
      return () => {};
    });
    const deck = createDeckStore();
    const usage = createPaneUsage();
    usage.registerNormalizer("codex", (_payload, at) => ({
      account: null,
      pane: { agent: "codex", reportedAt: at, context: { usedPct: 20, usedTokens: 53_000 } },
      calls: [call],
      runsOn: { sessionId: "s-1", choice: { id: "alpha", effort: "high" } },
    }));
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
      { measured, ran, book, link: () => {}, heard: () => {}, restored: () => {} },
    );
  });

  it("is the main conversation's, never a subagent's, whose calls still count", () => {
    const payload = { agent: "codex", session: "s-1", catchUp: false };
    hear({ paneId: "pane-1", terminalId: 7, payload: { ...payload, subagent: true } });
    expect(measured).not.toHaveBeenCalled();
    expect(ran).not.toHaveBeenCalled();
    expect(book).toHaveBeenCalledWith("pane-1", [call], "s-1");
    hear({ paneId: "pane-1", terminalId: 7, payload });
    expect(measured.mock.calls).toEqual([["pane-1", 7, "s-1", 53_000]]);
    expect(ran.mock.calls).toEqual([["pane-1", "s-1", { id: "alpha", effort: "high" }]]);
  });
});
