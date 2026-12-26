import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentStatus } from "@keepdeck/plugin-api";
import { onAgentStatus } from "../ipc/status";
import type { BridgeReport } from "../ipc/bridgeReport";
import { createAgentStatusChannel } from "./agentStatusChannel";
import { createAgentStatusTracker } from "./agentStatusTracker";
import { createPaneAttribution } from "./paneAttribution";
import { createDeckStore } from "./deckStore";
import { createDeckActions } from "./deckActions";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { seatOnRoot } from "../domain/deck/teams/testSupport";

vi.mock("../ipc/status", () => ({ onAgentStatus: vi.fn() }));
vi.mock("../ipc/log", () => ({ log: { debug: vi.fn(), warn: vi.fn(), info: vi.fn() } }));

/** An agent whose every report, a hook's or its store's, is a compaction. */
const status: AgentStatus = {
  normalize: (_payload, at) => ({ kind: "context-compacted", at }),
  attribute: () => ({ event: null, actor: "main", status: true }),
};

describe("a compaction on its way to the role", () => {
  let hear: (report: BridgeReport) => void;
  const told = vi.fn();
  const rebuilt = vi.fn();

  beforeEach(() => {
    told.mockReset();
    rebuilt.mockReset();
    vi.mocked(onAgentStatus).mockImplementation(async (listener) => {
      hear = listener;
      return () => {};
    });
    const deck = createDeckStore();
    createDeckActions(deck).createWorkspace(
      seatOnRoot({
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "ws",
        cwd: "/repo",
        worktreeBaseDir: null,
        panes: [{ id: "pane-1", agentType: "kimi" }],
      }),
    );
    const tracker = createAgentStatusTracker();
    tracker.onContextRebuilt(rebuilt);
    createAgentStatusChannel(
      deck,
      { list: () => [{ entry: { id: "kimi", status } }], subscribe: () => () => {} },
      tracker,
      { subscribe: () => () => {}, state: () => ({ kind: "live", session: 7 }), canReport: () => true },
      createPaneAttribution({ workspaces: () => deck.getSnapshot().workspaces, reports: () => true, liveTerminal: () => 7, swapSources: () => [] }),
      { subscribe: () => () => {} },
      undefined,
      undefined,
      undefined,
      told,
    );
  });

  const record = { agent: "kimi", kind: "store.record", record: {}, session: "s-1" };
  const batch = { agent: "kimi", kind: "store.batch", records: [{}, {}], session: "s-1" };

  it("is told once for a live record or batch, with the terminal and the session of its store", () => {
    hear({ paneId: "pane-1", terminalId: 7, payload: record });
    hear({ paneId: "pane-1", terminalId: 7, payload: batch });
    expect(told.mock.calls).toEqual([["pane-1", 7, "s-1"], ["pane-1", 7, "s-1"]]);
  });

  it("is not told for a hook, which asks for the role itself", () => {
    hear({ paneId: "pane-1", terminalId: 7, payload: { agent: "kimi", event: { session_id: "s-1" } } });
    expect(told).not.toHaveBeenCalled();
  });

  it("is not told for a replay, another process, or a store no binding vouched for", () => {
    hear({ paneId: "pane-1", terminalId: 7, payload: { ...batch, reconcile: true } });
    hear({ paneId: "pane-1", terminalId: 7, payload: { ...record, contextOnly: true } });
    hear({ paneId: "pane-1", terminalId: 6, payload: record });
    // Neither does any of these re-state the briefing, but the last: its
    // compaction is this pane's, only its process is unknown.
    expect(rebuilt).not.toHaveBeenCalled();
    hear({ paneId: "pane-1", payload: record });
    expect(rebuilt).toHaveBeenCalledOnce();
    expect(told).not.toHaveBeenCalled();
  });
});
