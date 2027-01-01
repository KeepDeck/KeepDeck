import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageCall } from "@keepdeck/plugin-api";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { seatOnRoot } from "../domain/deck/teams/testSupport";
import { draftActions, type AllDeckActions } from "./deckActions";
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
  let deck: AllDeckActions;
  let announce: (bound: AcceptedBinding) => void;
  let ledger: { [door in keyof UsageLedgerDoors]: ReturnType<typeof vi.fn<UsageLedgerDoors[door]>> };

  const setup = () => {
    const store = createDeckStore(undefined, () => [{ id: "codex", label: "Codex", titleGlyphs: ["⠋"] }]);
    deck = draftActions(store);
    deck.createWorkspace(
      seatOnRoot({
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "Deck",
        folders: [{ id: "root", path: "/repo" }],
        worktreeBaseDir: null,
        panes: [
          { id: "pane-1", agentType: "claude", name: "lead", session: { id: "s-1", boundAt: BOUND_AT } },
          { id: "pane-2", agentType: "codex", autoTitle: "⠋ Fix the feed" },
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

  /** The messages sent, each as whose calls it holds. */
  const messages = () => ledger.book.mock.calls.map(([reports]) => reports.map(({ place, calls }) => `${place.paneId}: ${calls.map(({ id }) => id).join(" ")}`));

  it("is a pane's calls, with where the pane is, the session it holds and when the first came", async () => {
    const lane = setup();
    lane.book("pane-1", [call("a")]);
    await vi.advanceTimersByTimeAsync(100);
    lane.book("pane-1", [call("b")]);
    expect(ledger.book).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(150);
    expect(ledger.book.mock.calls).toEqual([
      [[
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
      ]],
    ]);
  });

  it("names the pane by its title without what its agent decorates it with", async () => {
    const lane = setup();
    lane.book("pane-2", [call("a")]);
    await vi.advanceTimersByTimeAsync(250);
    expect(ledger.book.mock.calls[0][0].map(({ place }) => place.paneName)).toEqual(["Fix the feed"]);
  });

  it("is one message every quarter second, however many calls and panes report", async () => {
    const lane = setup();
    for (let n = 0; n < 100; n += 1) lane.book(n % 2 === 0 ? "pane-1" : "pane-2", [call(`${n}`)]);
    await vi.advanceTimersByTimeAsync(250);
    expect(ledger.book).toHaveBeenCalledTimes(1);
    expect(ledger.book.mock.calls[0][0].map(({ place, calls }) => [place.paneId, calls.length])).toEqual([["pane-1", 50], ["pane-2", 50]]);
    lane.book("pane-1", [call("next")]);
    await vi.advanceTimersByTimeAsync(249);
    expect(ledger.book).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(messages()[1]).toEqual(["pane-1: next"]);
  });

  it("waits for the last message to arrive, for none may overtake it", async () => {
    const lane = setup();
    let arrived = () => {};
    ledger.book.mockReturnValueOnce(new Promise((resolve) => (arrived = resolve)));
    lane.book("pane-1", [call("a")]);
    await vi.advanceTimersByTimeAsync(250);
    lane.book("pane-1", [call("b")]);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(messages()).toEqual([["pane-1: a"]]);
    arrived();
    await vi.advanceTimersByTimeAsync(250);
    expect(messages()).toEqual([["pane-1: a"], ["pane-1: b"]]);
  });

  it("goes at once when the lane is disposed, and once", async () => {
    const lane = setup();
    lane.book("pane-1", [call("a")]);
    lane.dispose();
    expect(messages()).toEqual([["pane-1: a"]]);
    lane.book("pane-1", [call("b")]);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(ledger.book).toHaveBeenCalledTimes(1);
  });

  it("goes also when the pane left the deck meanwhile", async () => {
    const lane = setup();
    lane.book("pane-2", [call("a")]);
    deck.closeAgent("ws-1", "pane-2");
    await vi.advanceTimersByTimeAsync(250);
    expect(messages()).toEqual([["pane-2: a"]]);
  });

  it("is the session a report names beside the one the pane holds by then", async () => {
    const lane = setup();
    lane.book("pane-1", [call("first")]);
    deck.setPaneSession("ws-1", "pane-1", { id: "s-9", boundAt: BOUND_AT });
    lane.book("pane-1", [call("late")], "s-1");
    lane.book("pane-2", [call("early")]);
    await vi.advanceTimersByTimeAsync(250);
    expect(ledger.book.mock.calls[0][0].map(({ named, held }) => [named, held])).toEqual([
      [null, "s-1"],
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

  it("is nothing of a pane that left the deck, nor of a report without calls", async () => {
    const lane = setup();
    lane.book("pane-gone", [call("y")]);
    lane.book("pane-1", []);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(ledger.book).not.toHaveBeenCalled();
  });

  it("is said in the log when it did not get there, and the next is told all the same", async () => {
    const lane = setup();
    ledger.book.mockRejectedValueOnce(new Error("no door"));
    lane.book("pane-1", [call("a")]);
    await vi.advanceTimersByTimeAsync(250);
    expect(log.warn).toHaveBeenCalledTimes(1);
    lane.book("pane-1", [call("b")]);
    await vi.advanceTimersByTimeAsync(250);
    expect(ledger.book).toHaveBeenCalledTimes(2);
  });

  it("is no session any more once the lane is disposed", () => {
    setup().dispose();
    announce({ paneId: "pane-2", sessionId: "s-2" });
    expect(ledger.bound).not.toHaveBeenCalled();
  });
});
