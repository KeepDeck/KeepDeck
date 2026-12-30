import { beforeEach, describe, expect, it, vi } from "vitest";
import type { NormalizedUsage } from "../domain/usage";
import { createPaneUsage, type PaneUsageStore } from "./paneUsage";

// A fresh instance per test — the factory's whole point: no shared module
// state, no teardown hook.
let usage: PaneUsageStore;
beforeEach(() => {
  usage = createPaneUsage();
});

/** A fake agent whose normalizer echoes whatever the payload dictates —
 * the mechanics under test are dispatch, merging and pruning. */
function fake(result: NormalizedUsage | null) {
  return usage.registerNormalizer("fake", () => result);
}

const reported = (reportedAt: number): NormalizedUsage => ({
  account: { kind: "reported", windows: [], reportedAt, sourcePaneId: "" },
  pane: null,
});

describe("report", () => {
  it("dispatches by payload.agent, to the pane it came from", () => {
    const dispose = fake({ account: null, pane: { agent: "fake", reportedAt: 5 } });
    usage.report("pane-1", { agent: "fake" });
    expect(usage.getSnapshot().panes.get("pane-1")).toMatchObject({ agent: "fake" });
    dispose();
  });

  it("hands back the calls and stores a report carries, and nothing of a report nobody reads", () => {
    const call = {
      id: "msg_1",
      at: 1,
      provider: "anthropic",
      model: "claude-opus-5-5",
      tokens: { input: 1, cacheRead: 0, cacheWrite: 0, output: 2 },
    };
    const carrying = fake({ account: null, pane: null, calls: [call], links: ["thread-2"] });
    expect(usage.report("pane-1", { agent: "fake" })).toEqual({
      calls: [call],
      links: ["thread-2"],
      claim: null,
    });
    carrying();
    const bare = fake({ account: null, pane: { agent: "fake", reportedAt: 1 } });
    expect(usage.report("pane-1", { agent: "fake" })).toEqual({ calls: undefined, links: undefined, reportedAt: 1, claim: null });
    bare();
    expect(usage.report("pane-1", { agent: "nobody" })).toBeNull();
  });

  it("says which session the calls belong to: the tail's, else the one the report names", () => {
    const call = {
      id: "msg_1",
      at: 1,
      provider: "anthropic",
      model: "claude-opus-5-5",
      tokens: { input: 1, cacheRead: 0, cacheWrite: 0, output: 2 },
    };
    const dispose = fake({
      account: null,
      pane: { agent: "fake", sessionId: "s-named", reportedAt: 1 },
      calls: [call],
    });
    // A tail's report is stamped with the session it was armed for.
    expect(usage.report("pane-1", { agent: "fake", session: "s-tail" })).toMatchObject({ sessionId: "s-tail" });
    // A bridge report names its own.
    expect(usage.report("pane-1", { agent: "fake" })).toMatchObject({ sessionId: "s-named" });
    dispose();
    // Neither says: the pane's session is the call book's to take.
    const silent = fake({ account: null, pane: null, calls: [call] });
    expect(usage.report("pane-1", { agent: "fake" })).not.toHaveProperty("sessionId");
    silent();
  });

  it("ignores unknown agents and unrecognizable payloads", () => {
    usage.report("pane-1", { agent: "nobody" });
    usage.report("pane-1", "garbage");
    usage.report("pane-1", { noAgent: true });
    expect(usage.getSnapshot().panes.size).toBe(0);
  });

  it("offers a measurement only for fresh live context in this report", () => {
    const numbers = fake({
      account: null,
      pane: { agent: "fake", context: { usedTokens: 42 }, reportedAt: 1 },
    });
    const report = { agent: "fake", session: "s" };
    expect(usage.report("p", report)).toMatchObject({ usedTokens: 42, sessionId: "s" });
    expect(usage.report("p", { ...report, catchUp: true })?.usedTokens).toBeUndefined();
    numbers();
    const partial = fake({ account: null, pane: { agent: "fake", reportedAt: 2 } });
    expect(usage.report("p", report)?.usedTokens).toBeUndefined();
    partial();
  });

  it("tells what a conversation runs on, but not from a replay", () => {
    const runsOn = { sessionId: "s-1", choice: { id: "alpha", effort: "high" } };
    fake({ account: null, pane: { agent: "fake", reportedAt: 1 }, runsOn });
    expect(usage.report("pane-1", { agent: "fake" })?.runsOn).toEqual(runsOn);
    expect(usage.report("pane-1", { agent: "fake", catchUp: true })).not.toHaveProperty("runsOn");
  });

  it("merges partial pane reports instead of replacing them", () => {
    const window = fake({
      account: null,
      pane: { agent: "fake", sessionId: "s-1", context: { windowTokens: 200 }, reportedAt: 1 },
    });
    usage.report("pane-1", { agent: "fake" });
    window();
    const numbers = fake({
      account: null,
      pane: { agent: "fake", context: { usedTokens: 42 }, reportedAt: 2 },
    });
    usage.report("pane-1", { agent: "fake" });
    numbers();
    expect(usage.getSnapshot().panes.get("pane-1")).toEqual({
      agent: "fake",
      sessionId: "s-1",
      context: { windowTokens: 200, usedTokens: 42 },
      reportedAt: 2,
    });
  });

  it("keeps the snapshot referentially stable when nothing changes", () => {
    const before = usage.getSnapshot();
    usage.report("pane-1", { agent: "nobody" });
    expect(usage.getSnapshot()).toBe(before);
  });

  it("tells nobody of a report that restates the pane, and keeps its object", () => {
    fake({
      account: null,
      pane: { agent: "fake", context: { usedTokens: 42 }, reportedAt: 1 },
    });
    usage.report("pane-1", { agent: "fake" });
    const before = usage.getSnapshot();
    const listener = vi.fn();
    const unsubscribe = usage.subscribe(listener);
    usage.report("pane-1", { agent: "fake" });
    expect(listener).not.toHaveBeenCalled();
    expect(usage.getSnapshot()).toBe(before);
    unsubscribe();
  });

  it("notifies subscribers once per applied report", () => {
    const dispose = fake({ account: null, pane: { agent: "fake", reportedAt: 1 } });
    const listener = vi.fn();
    const unsubscribe = usage.subscribe(listener);
    usage.report("pane-1", { agent: "fake" });
    expect(listener).toHaveBeenCalledTimes(1);
    unsubscribe();
    dispose();
  });

});

describe("what a report says of the limits", () => {
  /** The claim of a report of an agent that states its account as of when it
   * is told the report was made. */
  const claimOf = (payload: Record<string, unknown>, at: number) => {
    usage.registerNormalizer("fake", (_payload, asOf) => reported(asOf));
    return usage.report("pane-1", { agent: "fake", ...payload }, at)?.claim;
  };

  it("is handed on with the agent and the pane it came from, and changes nothing here", () => {
    const listener = vi.fn();
    usage.subscribe(listener);
    expect(claimOf({}, 3_000)).toEqual({
      agent: "fake", pane: "pane-1", replay: false, takenAt: null, account: reported(3_000).account, witness: { kind: "notNeeded" },
    });
    expect(listener).not.toHaveBeenCalled();
  });

  it("is dated by its source, whenever it arrives: the time it states, else its file's", () => {
    const dated = (payload: Record<string, unknown>) => {
      const claim = claimOf(payload, 99_000);
      return [claim?.account?.reportedAt, claim?.takenAt];
    };
    expect(dated({ sourceAt: 1_000, sourceMtimeMs: 1_100 })).toEqual([1_000, 1_000]);
    // A file's time says when the file was written, not when this was read.
    expect(dated({ sourceMtimeMs: 2_000 })).toEqual([2_000, null]);
    expect(dated({ sourceAt: "not-an-iso-time", sourceMtimeMs: 2_000 })).toEqual([2_000, null]);
  });

  it("is never dated ahead of its arrival", () => {
    const ahead = { sourceAt: "2099-01-01T00:00:00.000Z" };
    expect(claimOf({ ...ahead, sourceMtimeMs: 2_000 }, 99_000)?.account?.reportedAt).toBe(2_000);
    expect(claimOf(ahead, 99_000)?.account?.reportedAt).toBe(99_000);
    // Of a replay nothing says how old it is then: as old as can be.
    expect(claimOf({ ...ahead, catchUp: true }, 99_000)).toMatchObject({ replay: true, takenAt: null, account: { reportedAt: 0 } });
  });

  it("carries a session's counters without an account too", () => {
    fake({ account: null, pane: null, accountActivity: { sessionId: "s-1", costUsd: 2, apiDurationMs: 5 } });
    expect(usage.report("pane-1", { agent: "fake" })?.claim).toMatchObject({
      account: null, witness: { kind: "seen", session: "s-1", costUsd: 2, apiMs: 5 },
    });
  });
});

describe("a pane that starts over", () => {
  it("is told of when its session is cleared or changes, and once when its pane is gone", () => {
    const anew = vi.fn();
    usage = createPaneUsage(anew);
    fake({ account: null, pane: { agent: "fake", sessionId: "s-1", reportedAt: 1 } });
    usage.report("pane-1", { agent: "fake" });
    usage.beginPaneSession("pane-1", "s-1");
    expect(anew).not.toHaveBeenCalled();
    usage.beginPaneSession("pane-1", "s-2");
    expect(anew.mock.calls).toEqual([["pane-1"]]);
    usage.report("pane-1", { agent: "fake" });
    usage.clearPane("pane-1");
    expect(anew).toHaveBeenCalledTimes(2);
    usage.report("pane-1", { agent: "fake" });
    usage.retainPanes(new Set(["pane-2"]));
    usage.retainPanes(new Set(["pane-2"]));
    expect(anew).toHaveBeenCalledTimes(3);
  });

  it("is told of though all it ever said was of the limits", () => {
    const anew = vi.fn();
    usage = createPaneUsage(anew);
    fake(reported(1));
    usage.report("pane-1", { agent: "fake" });
    usage.retainPanes(new Set());
    expect(anew.mock.calls).toEqual([["pane-1"]]);
  });
});

describe("retainPanes", () => {
  it("drops closed panes", () => {
    const dispose = fake({ account: null, pane: { agent: "fake", reportedAt: 1 } });
    usage.report("pane-1", { agent: "fake" });
    usage.report("pane-2", { agent: "fake" });
    dispose();

    usage.retainPanes(new Set(["pane-2"]));
    expect([...usage.getSnapshot().panes.keys()]).toEqual(["pane-2"]);
  });

  it("is a no-op (no notify) when every pane is still live", () => {
    const dispose = fake({
      account: null,
      pane: { agent: "fake", reportedAt: 1 },
    });
    usage.report("pane-1", { agent: "fake" });
    dispose();
    const listener = vi.fn();
    const unsubscribe = usage.subscribe(listener);
    usage.retainPanes(new Set(["pane-1", "pane-ghost"]));
    expect(listener).not.toHaveBeenCalled();
    unsubscribe();
  });
});

describe("clearPane", () => {
  it("starts a pane generation over", () => {
    const dispose = fake({
      account: null,
      pane: { agent: "fake", sessionId: "old", reportedAt: 1 },
    });
    usage.report("pane-1", { agent: "fake" });

    usage.clearPane("pane-1");

    expect(usage.getSnapshot().panes.has("pane-1")).toBe(false);
    dispose();
  });

  it("resets live provenance so resumed catch-up can seed the pane", () => {
    const live = fake({
      account: null,
      pane: { agent: "fake", sessionId: "old", reportedAt: 1 },
    });
    usage.report("pane-1", { agent: "fake" });
    live();
    usage.clearPane("pane-1");

    const replay = fake({
      account: null,
      pane: { agent: "fake", sessionId: "resumed", reportedAt: 2 },
    });
    usage.report("pane-1", { agent: "fake", catchUp: true });

    expect(usage.getSnapshot().panes.get("pane-1")?.sessionId).toBe("resumed");
    replay();
  });

  it("keeps a new-session report that overtook its binding", () => {
    const dispose = fake({
      account: null,
      pane: { agent: "fake", sessionId: "session-new", reportedAt: 2 },
    });
    usage.report("pane-1", { agent: "fake" });
    const beforeBinding = usage.getSnapshot();

    usage.beginPaneSession("pane-1", "session-new");

    expect(usage.getSnapshot()).toBe(beforeBinding);
    expect(usage.getSnapshot().panes.get("pane-1")?.sessionId).toBe("session-new");
    dispose();
  });
});

describe("catch-up reports", () => {
  it("merge complementary replay events — one arm is several partials", () => {
    // The tailer deliberately splits catch-up into context-first partials
    // (kimi: llm.request then usage.record). Both must land and merge.
    const window = fake({
      account: null,
      pane: { agent: "fake", context: { windowTokens: 200_000 }, reportedAt: 1 },
    });
    usage.report("pane-1", { agent: "fake", catchUp: true });
    window();
    const numbers = fake({
      account: null,
      pane: { agent: "fake", context: { usedTokens: 40 }, reportedAt: 2 },
    });
    usage.report("pane-1", { agent: "fake", catchUp: true });
    numbers();
    expect(usage.getSnapshot().panes.get("pane-1")).toEqual({
      agent: "fake",
      context: { windowTokens: 200_000, usedTokens: 40 },
      reportedAt: 2,
    });
  });

  it("fills live pane gaps from replay without overwriting live fields", () => {
    const live = fake({
      account: null,
      pane: {
        agent: "fake",
        context: { usedPct: 30 },
        reportedAt: 20,
      },
    });
    usage.report("pane-1", { agent: "fake" });
    live();
    const replay = fake({
      account: null,
      pane: {
        agent: "fake",
        sequence: 3,
        context: { usedPct: 10, windowTokens: 200_000 },
        reportedAt: 10,
      },
    });
    usage.report("pane-1", { agent: "fake", catchUp: true });
    replay();

    expect(usage.getSnapshot().panes.get("pane-1")).toEqual({
      agent: "fake",
      sequence: 3,
      context: { usedPct: 30, windowTokens: 200_000 },
      reportedAt: 20,
    });
  });

  it("seed a pane that has no live data of its own", () => {
    fake({ account: null, pane: { agent: "fake", context: { usedPct: 99 }, reportedAt: 99 } });
    usage.report("pane-new", { agent: "fake", catchUp: true });
    expect(usage.getSnapshot().panes.get("pane-new")).toMatchObject({ context: { usedPct: 99 } });
  });
});

describe("registerNormalizer", () => {
  it("unregisters only its own registration", () => {
    const first = usage.registerNormalizer("fake", () => null);
    const second = usage.registerNormalizer("fake", () => reported(9));
    first(); // stale dispose must not evict the replacement
    expect(usage.report("pane-1", { agent: "fake" })?.claim).toMatchObject({ account: { reportedAt: 9 } });
    second();
  });
});
