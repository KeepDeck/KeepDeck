import { beforeEach, describe, expect, it, vi } from "vitest";
import { isJsonRecord, type AgentStatus } from "@keepdeck/plugin-api";
import { onAgentStatus } from "../ipc/status";
import type { BridgeReport } from "../ipc/bridgeReport";
import type { TerminalFact } from "../ipc/generated/terminal/TerminalFact";
import { deckState, teamedWorkspace } from "../domain/deck/reducer.testSupport";
import { createAgentStatusChannel } from "./agentStatusChannel";
import type { HookReplies } from "./mail/hookReply";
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
        folders: [{ id: "root", path: "/repo" }],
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
      { paneOf: () => "pane-1", subscribe: () => () => {}, state: () => ({ kind: "live", session: 7 }), canReport: () => true },
      createPaneAttribution({ workspaces: () => deck.getSnapshot().workspaces, reports: () => true, slot: () => ({ kind: "live", session: 7 }), swapSources: () => [] }),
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

it("reads only the named slot for process, conversation and terminal updates", () => {
  vi.mocked(onAgentStatus).mockResolvedValue(() => {});
  const deck = createDeckStore(deckState({ workspaces: [teamedWorkspace("ws-1", ["p", "q"])] }));
  let changed!: (id: string) => void;
  let began!: (id: string) => void;
  let tell!: (fact: TerminalFact) => void;
  const state = vi.fn((id: string) => ({ kind: "live" as const, session: id === "p" ? 7 : 8 }));
  const channel = createAgentStatusChannel(deck, { list: () => [], subscribe: () => () => {} }, createAgentStatusTracker(), {
    subscribe(fn) { changed = fn; return () => {}; },
    onSessionBegan(fn) { began = fn; return () => {}; },
    paneOf: (id) => id === 8 ? "q" : null, state, canReport: () => true,
  }, createPaneAttribution({ workspaces: () => deck.getSnapshot().workspaces, reports: () => true, swapSources: () => [] }),
  { subscribe: () => () => {} }, undefined, undefined, { subscribe(fn) { tell = fn; return () => {}; } });
  state.mockClear();
  changed("q");
  began("q");
  for (const session of [8, 77]) tell({ kind: "programStatus", session, state: "clear", app: null, id: null, reason: null, progress: null });
  expect(state.mock.calls).toEqual([["q"], ["q"], ["q"]]);
  channel.dispose();
});

describe("a failure belongs to one launch and conversation", () => {
  function launch() {
    let hear!: (report: BridgeReport) => void;
    vi.mocked(onAgentStatus).mockImplementation(async (handler) => {
      hear = handler;
      return () => {};
    });
    let sync!: (paneId: string) => void;
    let session = 7;
    let kind: "live" | "starting" | "exited" | "none" = "live";
    const answer = vi.fn<HookReplies["answer"]>();
    const available = vi.fn(() => true);
    const slot = () => {
      if (kind === "live") return { kind, session } as const;
      if (kind === "exited") return { kind, session, code: 0 } as const;
      return { kind } as const;
    };
    const deck = createDeckStore();
    createDeckActions(deck).createWorkspace(seatOnRoot({
      id: "ws-1", instance: createWorkspaceInstance(), name: "ws", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null,
      panes: [{ id: "p", agentType: "test", session: { id: "same", boundAt: "2026-12-25T00:00:00Z" } }],
    }));
    const tracker = createAgentStatusTracker();
    const reports: AgentStatus = {
      attribute: () => ({ event: null, actor: "main", status: true }),
      normalize: (payload, at) => isJsonRecord(payload) && payload.event === "start"
        ? { kind: "turn-start", at }
        : { kind: "turn-failed", at, error: "APIError", httpStatus: 429 },
    };
    const attribution = createPaneAttribution({
      workspaces: () => deck.getSnapshot().workspaces, reports: available, slot, swapSources: () => [],
    });
    createAgentStatusChannel(deck,
      { list: () => [{ entry: { id: "test", status: reports } }], subscribe: () => () => {} }, tracker,
      {
        state: slot,
        paneOf: (id) => id === session ? "p" : null,
        canReport: available,
        subscribe(fn) { sync = fn; return () => {}; },
      },
      attribution, { subscribe: () => () => {} }, answer);
    return {
      answer, available, attribution, actions: createDeckActions(deck),
      move(next: typeof kind, id = session) { kind = next; session = id; sync("p"); },
      activity: () => tracker.getSnapshot().panes.get("p"),
      start: (terminalId = session) => hear({ paneId: "p", terminalId, payload: { agent: "test", event: "start" } }),
      fail: (terminalId?: number, source = "same") => hear({
        paneId: "p", terminalId, payload: { agent: "test", kind: "store.record", record: {}, session: source },
      }),
    };
  }

  it("refuses a delayed prompt before handover while the next spawn has no id", () => {
    const h = launch();
    h.attribution.retire("p");
    h.move("exited");
    h.move("none");
    h.move("starting");
    h.start(7);
    expect(h.activity()).toBeUndefined();
    expect(h.answer).not.toHaveBeenCalled();

    h.start(8);
    expect(h.answer).toHaveBeenCalledOnce();
    expect(h.activity()?.state).toBe("working");
    h.move("live", 8);
    expect(h.activity()?.state).toBe("working");
  });

  it("recognizes even a terminal that exited before its spawn answered", () => {
    const h = launch();
    h.move("starting");
    h.move("exited", 8);
    h.move("none");
    h.move("starting");
    h.start(7);
    h.start(8);
    expect(h.answer).not.toHaveBeenCalled();
    h.start(9);
    expect(h.answer).toHaveBeenCalledOnce();
  });

  it.each(["plan retired", "terminal replaced", "conversation replaced", "role renamed"])("rechecks the live pane after an awaited hook reply (%s)", async (change) => {
    const h = launch();
    let finish!: () => void;
    const pending = new Promise<undefined>((resolve) => { finish = () => resolve(undefined); });
    h.answer.mockReturnValueOnce(pending);
    h.start();
    switch (change) {
      case "plan retired":
        h.available.mockReturnValue(false);
        break;
      case "terminal replaced":
        h.move("live", 8);
        break;
      case "conversation replaced":
        h.actions.setPaneSession("ws-1", "p", { id: "new", boundAt: "2026-12-25T00:01:00Z" });
        break;
      case "role renamed":
        h.actions.settleRoster("ws-1", "root-ws-1", "ws", [{ paneId: "p", role: "writer", roleId: null }]);
        break;
    }
    finish();
    await pending;
    expect(h.activity()?.state).toBe(change === "role renamed" ? "working" : "started");
  });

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
