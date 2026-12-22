import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageCall } from "@keepdeck/plugin-api";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { seatOnRoot } from "../domain/deck/teams/testSupport";
import { createDeckActions, type DeckActions } from "./deckActions";
import { createDeckStore } from "./deckStore";
import type { AcceptedBinding } from "./sessionBinding";

const log = vi.hoisted(() => ({ debug: vi.fn(), warn: vi.fn(), info: vi.fn() }));
vi.mock("../ipc/log", () => ({ log }));
import { createUsageCallsLane, type UsageLedgerDoors } from "./usageChannelCalls";

const BOUND_AT = "2026-11-08T09:00:00.000Z";

const call = (id: string): UsageCall => ({
  id,
  at: 10,
  provider: "anthropic",
  model: "claude-opus-5-5",
  tokens: { input: 1, cacheRead: 0, cacheWrite: 0, output: 1 },
});

describe("what the usage ledger is told of the panes", () => {
  let deck: DeckActions;
  let announce: (bound: AcceptedBinding) => void;
  let ledger: { [door in keyof UsageLedgerDoors]: ReturnType<typeof vi.fn<UsageLedgerDoors[door]>> };

  const setup = () => {
    const store = createDeckStore();
    deck = createDeckActions(store);
    deck.createWorkspace(
      seatOnRoot({
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "Deck",
        cwd: "/repo",
        worktreeBaseDir: null,
        panes: [
          { id: "pane-1", agentType: "claude", name: "lead", session: { id: "s-1", boundAt: BOUND_AT } },
          { id: "pane-2", agentType: "codex" },
        ],
      }),
    );
    const bindings = {
      subscribe: (listener: (bound: AcceptedBinding) => void) => {
        announce = listener;
        return () => (announce = () => {});
      },
    };
    return createUsageCallsLane({ deck: store, bindings }, ledger);
  };

  beforeEach(() => {
    vi.useFakeTimers({ now: 1_000 });
    ledger = { bound: vi.fn<UsageLedgerDoors["bound"]>(() => Promise.resolve()), book: vi.fn<UsageLedgerDoors["book"]>(() => Promise.resolve()) };
    log.warn.mockClear();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("is a pane's calls as they arrive, with where the pane is and the session it holds", () => {
    setup().book("pane-1", [call("a"), call("b")]);
    expect(ledger.book.mock.calls).toEqual([
      [
        {
          agent: "claude",
          named: null,
          held: "s-1",
          place: {
            workspaceId: "ws-1",
            workspaceName: "Deck",
            workspaceCwd: "/repo",
            paneId: "pane-1",
            paneName: "lead",
            // On the workspace's root team, recorded like any team.
            team: { kind: "member", id: "root-ws-1", name: "Deck", role: "pane-1" },
          },
          at: 1_000,
          calls: [call("a"), call("b")],
        },
      ],
    ]);
  });

  it("is the session a report names beside the one the pane holds by then", () => {
    const lane = setup();
    deck.setPaneSession("ws-1", "pane-1", { id: "s-9", boundAt: BOUND_AT });
    lane.book("pane-1", [call("late")], "s-1");
    lane.book("pane-2", [call("early")]);
    expect(ledger.book.mock.calls.map(([{ named, held }]) => [named, held])).toEqual([
      ["s-1", "s-9"],
      [null, null],
    ]);
  });

  it("is a session at the instant the deck accepts it", () => {
    setup();
    announce({ paneId: "pane-2", sessionId: "s-2" });
    announce({ paneId: "pane-gone", sessionId: "s-3" });
    expect(ledger.bound.mock.calls).toEqual([["codex", "s-2", 1_000]]);
  });

  it("is nothing of a pane that left the deck, nor of a report without calls", () => {
    const lane = setup();
    lane.book("pane-gone", [call("y")]);
    lane.book("pane-1", []);
    expect(ledger.book).not.toHaveBeenCalled();
  });

  it("is said in the log when it did not get there, and the next is told all the same", async () => {
    const lane = setup();
    ledger.book.mockRejectedValueOnce(new Error("no door"));
    lane.book("pane-1", [call("a")]);
    await vi.advanceTimersByTimeAsync(0);
    expect(log.warn).toHaveBeenCalledTimes(1);
    lane.book("pane-1", [call("b")]);
    expect(ledger.book).toHaveBeenCalledTimes(2);
  });

  it("is no session any more once the lane is disposed", () => {
    setup().dispose();
    announce({ paneId: "pane-2", sessionId: "s-2" });
    expect(ledger.bound).not.toHaveBeenCalled();
  });
});
