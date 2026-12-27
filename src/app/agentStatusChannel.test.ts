import { beforeEach, describe, expect, it, vi } from "vitest";
import { isJsonRecord, type AgentStatus } from "@keepdeck/plugin-api";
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

describe("a failure belongs to one launch and conversation", () => {
  function launch() {
    let hear!: (report: BridgeReport) => void;
    vi.mocked(onAgentStatus).mockImplementation(async (handler) => {
      hear = handler;
      return () => {};
    });
    let sync!: () => void;
    let session = 7;
    let kind: "live" | "starting" | "exited" = "live";
    const deck = createDeckStore();
    createDeckActions(deck).createWorkspace(seatOnRoot({
      id: "ws-1", instance: createWorkspaceInstance(), name: "ws", cwd: "/repo", worktreeBaseDir: null,
      panes: [{ id: "p", agentType: "test", session: { id: "same", boundAt: "2026-12-25T00:00:00Z" } }],
    }));
    const tracker = createAgentStatusTracker();
    const reports: AgentStatus = {
      attribute: () => ({ event: null, actor: "main", status: true }),
      normalize: (payload, at) => isJsonRecord(payload) && payload.event === "start"
        ? { kind: "turn-start", at }
        : { kind: "turn-failed", at, error: "APIError", httpStatus: 429 },
    };
    createAgentStatusChannel(deck,
      { list: () => [{ entry: { id: "test", status: reports } }], subscribe: () => () => {} }, tracker,
      { state: () => ({ kind, session }), canReport: () => true, subscribe(fn) { sync = fn; return () => {}; } },
      createPaneAttribution({ workspaces: () => deck.getSnapshot().workspaces, reports: () => true, swapSources: () => [] }),
      { subscribe: () => () => {} });
    return {
      move(next: typeof kind, id: number) { kind = next; session = id; sync(); },
      activity: () => tracker.getSnapshot().panes.get("p"),
      start: () => hear({ paneId: "p", terminalId: session, payload: { agent: "test", event: "start" } }),
      fail: (terminalId?: number, source = "same") => hear({
        paneId: "p", terminalId, payload: { agent: "test", kind: "store.record", record: {}, session: source },
      }),
    };
  }

  it("drops a prior terminal's result on replacement, during startup, after exit and on redelivery", () => {
    const h = launch();
    h.fail(7);
    expect(h.activity()?.state).toBe("started");
    h.start();
    h.fail(7);
    expect(h.activity()).toMatchObject({ state: "failed", httpStatus: 429 });
    h.move("live", 8);
    expect(h.activity()?.state).toBe("started");
    h.start();
    const fresh = h.activity();
    expect(fresh?.state).toBe("working");
    h.fail(7);
    h.fail(8, "old");
    h.fail();
    expect(h.activity()).toBe(fresh);
    h.move("starting", 9);
    h.fail(8);
    expect(h.activity()).toBeUndefined();
    h.move("live", 9);
    h.start();
    h.fail(9);
    expect(h.activity()?.state).toBe("failed");
    h.move("exited", 9);
    h.fail(9);
    expect(h.activity()).toBeUndefined();
  });
});
