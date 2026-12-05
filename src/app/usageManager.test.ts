import { beforeEach, describe, expect, it, vi } from "vitest";
import type { NormalizedUsage } from "../domain/usage";
import { createUsageManager, type UsageManager } from "./usageManager";
import { gatedLimitsNormalizer, gatedLimitsReport } from "./gatedLimits.testSupport";

// A fresh instance per test — the factory's whole point: no shared module
// state, no teardown hook.
let usage: UsageManager;
beforeEach(() => {
  usage = createUsageManager();
});

/** A fake agent whose normalizer echoes whatever the payload dictates —
 * the mechanics under test are dispatch, freshest-wins and pruning. */
function fake(result: NormalizedUsage | null) {
  return usage.registerNormalizer("fake", () => result);
}

const reported = (reportedAt: number): NormalizedUsage => ({
  account: { kind: "reported", windows: [], reportedAt, sourcePaneId: "" },
  pane: null,
});

describe("report", () => {
  it("dispatches by payload.agent and records the source pane", () => {
    const dispose = fake({
      account: { kind: "reported", windows: [], reportedAt: 5, sourcePaneId: "" },
      pane: { agent: "fake", reportedAt: 5 },
    });
    usage.report("pane-1", { agent: "fake" });
    const snapshot = usage.getSnapshot();
    expect(snapshot.accounts.get("fake")).toMatchObject({
      kind: "reported",
      sourcePaneId: "pane-1",
    });
    expect(snapshot.panes.get("pane-1")).toMatchObject({ agent: "fake" });
    dispose();
  });

  it("hands back the calls and stores a report carries, and null for none", () => {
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
    });
    carrying();
    const bare = fake({ account: null, pane: { agent: "fake", reportedAt: 1 } });
    expect(usage.report("pane-1", { agent: "fake" })).toBeNull();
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
    expect(usage.getSnapshot().accounts.size).toBe(0);
    expect(usage.getSnapshot().panes.size).toBe(0);
  });

  it("collapses account reports freshest-wins across panes", () => {
    const dispose = fake(reported(10));
    usage.report("pane-new", { agent: "fake" });
    dispose();
    const older = fake(reported(3));
    usage.report("pane-old", { agent: "fake" });
    older();
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 10,
      sourcePaneId: "pane-new",
    });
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
    const dispose = fake(reported(1));
    const listener = vi.fn();
    const unsubscribe = usage.subscribe(listener);
    usage.report("pane-1", { agent: "fake" });
    expect(listener).toHaveBeenCalledTimes(1);
    unsubscribe();
    dispose();
  });

  it("ranks live tailed account data by source time instead of delivery time", () => {
    usage.setAccount("fake", {
      kind: "reported",
      windows: [],
      reportedAt: 2_000,
      sourcePaneId: "",
    });
    const dispose = usage.registerNormalizer("fake", (_payload, at) =>
      reported(at),
    );

    // Written before the poll but delivered after it: must not downgrade.
    usage.report(
      "pane-1",
      { agent: "fake", sourceAt: 1_000, sourceMtimeMs: 1_100 },
      3_000,
    );
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 2_000,
    });

    // A genuinely newer source still wins, independently of receipt time.
    usage.report("pane-1", { agent: "fake", sourceAt: 2_500 }, 4_000);
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 2_500,
    });
    dispose();
  });

  it("a stale session's echo (older source mtime) cannot clobber a fresher one", () => {
    // The account-jumping bug: the claude reporter stamps each report with the
    // transcript's mtime (the session's last-turn time). An active pane's turn
    // and an idle pane's frozen refresh echo then race across panes — the echo
    // is DELIVERED later but carries an OLDER capture time, so it must lose.
    const dispose = usage.registerNormalizer("fake", (_payload, at) => reported(at));
    usage.report("pane-active", { agent: "fake", sourceMtimeMs: 10_000 }, 50_000);
    usage.report("pane-idle", { agent: "fake", sourceMtimeMs: 3_000 }, 60_000);
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 10_000,
      sourcePaneId: "pane-active",
    });
    dispose();
  });

});

describe("account activity gate", () => {
  /** A reporter that re-sends frozen limits on a timer (claude's statusline
   * is one): the week's limit beside the session's API cumulatives. */
  const line = (
    sessionId: string,
    weekPct: number | null,
    costUsd: number,
    apiDurationMs: number,
    extra: Record<string, unknown> = {},
  ) => ({
    ...gatedLimitsReport("gated", sessionId, weekPct, costUsd, apiDurationMs),
    ...extra,
  });
  const week = () => usage.getSnapshot().accounts.get("gated");

  beforeEach(() => {
    usage.registerNormalizer("gated", gatedLimitsNormalizer);
  });

  it("keeps an idle pane's frozen limits out, however the envelope is dated", () => {
    // The sawtooth, end to end: the active pane is witnessed at 69%; an idle
    // pane re-sends its frozen 67% every refresh, its transcript mtime moved
    // by claude's hourly housekeeping — newer, missing, or in the future.
    usage.report("active", line("s-a", 68, 1.0, 1_000), 1_000);
    usage.report("active", line("s-a", 69, 1.2, 1_400), 2_000);
    usage.report("idle", line("s-b", 67, 0.5, 900), 2_500);
    for (const [at, extra] of [
      [3_000, { sourceMtimeMs: 2_900 }],
      [4_000, {}],
      [5_000, { sourceMtimeMs: 9_999_999_999_999 }],
      [6_000, { sourceAt: 5_900 }],
    ] as const) {
      usage.report("idle", line("s-b", 67, 0.5, 900, extra), at);
    }
    expect(week()).toMatchObject({
      reportedAt: 2_000,
      sourcePaneId: "active",
      windows: [{ usedPct: 69 }],
    });
  });

  it("lets the idle pane in once it really calls the API, dated by receipt", () => {
    usage.report("active", line("s-a", 68, 1.0, 1_000), 1_000);
    usage.report("active", line("s-a", 69, 1.2, 1_400), 2_000);
    usage.report("idle", line("s-b", 67, 0.5, 900), 2_500);
    // A zero-cost call still moves the API time: activity.
    usage.report("idle", line("s-b", 70, 0.5, 950, { sourceMtimeMs: 1 }), 3_000);
    expect(week()).toMatchObject({
      reportedAt: 3_000,
      sourcePaneId: "idle",
      windows: [{ usedPct: 70 }],
    });
  });

  it("bounds an admitted claim's reading by the capture time it states, never by a file's mtime", () => {
    const readBy = () => {
      const account = week();
      return account?.kind === "reported" ? account.windows[0]?.readBy : undefined;
    };
    usage.report("pane", line("s-a", 68, 1.0, 1_000), 1_000);
    // Dated by receipt to be admitted; read by when it says it was taken.
    usage.report("pane", line("s-a", 69, 1.2, 1_400, { sourceAt: 1_900 }), 2_000);
    expect(week()).toMatchObject({ reportedAt: 2_000 });
    expect(readBy()).toBe(1_900);
    // An mtime says nothing of the reading: its receipt bounds it.
    usage.report("pane", line("s-a", 70, 1.4, 1_800, { sourceMtimeMs: 5 }), 3_000);
    expect(readBy()).toBe(3_000);
  });

  it("claims nothing from a first sighting — after boot the store stays empty", () => {
    usage.report("pane-1", line("s-1", 40, 2.0, 5_000), 1_000);
    expect(week()).toBeUndefined();
  });

  it("never mints a claim from a catch-up replay", () => {
    usage.report("pane-1", line("s-1", 40, 2.0, 5_000), 1_000);
    usage.report("pane-1", line("s-1", 41, 2.5, 6_000, { catchUp: true }), 2_000);
    expect(week()).toBeUndefined();
    // Nor did the replay advance the baseline: the next live step from the
    // first pair still counts.
    usage.report("pane-1", line("s-1", 41, 2.5, 6_000), 3_000);
    expect(week()).toMatchObject({ reportedAt: 3_000, windows: [{ usedPct: 41 }] });
  });

  it("spends the activity on a report without limits — a later echo claims nothing", () => {
    usage.report("pane-1", line("s-1", 40, 2.0, 5_000), 1_000);
    usage.report("pane-1", line("s-1", null, 2.5, 6_000), 2_000);
    // Same counters, limits now present: an echo of nothing new.
    usage.report("pane-1", line("s-1", 30, 2.5, 6_000), 3_000);
    expect(week()).toBeUndefined();
  });

  it("starts unknown again after the pane's lifetime is reset or ends", () => {
    usage.report("pane-1", line("s-1", 40, 2.0, 5_000), 1_000);
    usage.clearPane("pane-1");
    // Higher counters, but against no baseline: a first sighting again.
    usage.report("pane-1", line("s-1", 41, 2.5, 6_000), 2_000);
    expect(week()).toBeUndefined();

    usage.retainPanes(new Set());
    usage.report("pane-1", line("s-1", 42, 3.0, 7_000), 3_000);
    expect(week()).toBeUndefined();
    usage.report("pane-1", line("s-1", 43, 3.5, 8_000), 4_000);
    expect(week()).toMatchObject({ windows: [{ usedPct: 43 }] });
  });
});

describe("retainPanes", () => {
  it("drops closed panes but keeps account state", () => {
    const dispose = fake({
      account: { kind: "reported", windows: [], reportedAt: 1, sourcePaneId: "" },
      pane: { agent: "fake", reportedAt: 1 },
    });
    usage.report("pane-1", { agent: "fake" });
    usage.report("pane-2", { agent: "fake" });
    dispose();

    usage.retainPanes(new Set(["pane-2"]));
    const snapshot = usage.getSnapshot();
    expect([...snapshot.panes.keys()]).toEqual(["pane-2"]);
    expect(snapshot.accounts.get("fake")).toBeDefined();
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
  it("starts a pane generation over while preserving account usage", () => {
    const dispose = fake({
      account: { kind: "reported", windows: [], reportedAt: 1, sourcePaneId: "" },
      pane: { agent: "fake", sessionId: "old", reportedAt: 1 },
    });
    usage.report("pane-1", { agent: "fake" });

    usage.clearPane("pane-1");

    expect(usage.getSnapshot().panes.has("pane-1")).toBe(false);
    expect(usage.getSnapshot().accounts.get("fake")).toBeDefined();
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
  it("never overwrite LIVE data of this run", () => {
    const live = fake(reported(10));
    usage.report("pane-live", { agent: "fake" });
    live();
    // A freshly-armed pane replays an OLD snapshot stamped with receipt
    // time — without the mark it would outrank the live data above.
    const replay = fake({
      account: { kind: "reported", windows: [], reportedAt: 99, sourcePaneId: "" },
      pane: { agent: "fake", context: { usedPct: 99 }, reportedAt: 99 },
    });
    usage.report("pane-new", { agent: "fake", catchUp: true });
    replay();
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 10,
      sourcePaneId: "pane-live",
    });
    // The NEW pane had no live data of its own — the replay fills that gap.
    expect(usage.getSnapshot().panes.get("pane-new")).toMatchObject({
      context: { usedPct: 99 },
    });
  });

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

  it("beat a hydrated snapshot — replays are fresher than yesterday's cache", () => {
    // Boot hydration is NOT live provenance: a catch-up replay from the
    // actual session file must be allowed to update it.
    usage.setAccount("fake", {
      kind: "reported",
      windows: [],
      reportedAt: 1,
      sourcePaneId: "",
    });
    const replay = fake(reported(50));
    usage.report("pane-1", { agent: "fake", catchUp: true });
    replay();
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 50,
    });
  });

  it("rank against hydrated state by source time, not replay receipt time", () => {
    // Exact regression: a three-day-old rollout was armed today and its
    // receipt timestamp made 68% beat the genuinely current cached 49%.
    usage.setAccount("fake", {
      kind: "reported",
      windows: [],
      reportedAt: Date.parse("2026-07-19T12:00:00.000Z"),
      sourcePaneId: "",
    });
    const dispose = usage.registerNormalizer("fake", (_payload, at) =>
      reported(at),
    );
    usage.report(
      "pane-old",
      {
        agent: "fake",
        catchUp: true,
        sourceAt: "2026-07-16T22:13:08.000Z",
      },
      Date.parse("2026-07-19T15:57:00.000Z"),
    );
    dispose();

    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: Date.parse("2026-07-19T12:00:00.000Z"),
    });
  });

  it("accept file-mtime milliseconds as the replay fallback", () => {
    const dispose = usage.registerNormalizer("fake", (_payload, at) => reported(at));
    usage.report("pane-1", { agent: "fake", catchUp: true, sourceAt: 2_000 }, 99_000);
    dispose();
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 2_000,
    });
  });

  it("uses file mtime when the event timestamp is malformed", () => {
    const dispose = usage.registerNormalizer("fake", (_payload, at) =>
      reported(at),
    );
    usage.report(
      "pane-1",
      {
        agent: "fake",
        catchUp: true,
        sourceAt: "not-an-iso-time",
        sourceMtimeMs: 2_000,
      },
      99_000,
    );
    dispose();
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 2_000,
    });
  });

  it("rejects future provenance instead of poisoning freshest-wins", () => {
    usage.setAccount("fake", {
      kind: "reported",
      windows: [],
      reportedAt: 5_000,
      sourcePaneId: "",
    });
    const dispose = usage.registerNormalizer("fake", (_payload, at) =>
      reported(at),
    );
    usage.report(
      "pane-1",
      {
        agent: "fake",
        catchUp: true,
        sourceAt: "2099-01-01T00:00:00.000Z",
        sourceMtimeMs: 2_000,
      },
      99_000,
    );
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 5_000,
    });

    // With no valid fallback an unknown-age replay can fill an empty store,
    // but epoch time prevents it from outranking any real observation.
    usage = createUsageManager();
    const restore = usage.registerNormalizer("fake", (_payload, at) =>
      reported(at),
    );
    usage.report(
      "pane-1",
      { agent: "fake", catchUp: true, sourceAt: 100_000 },
      99_000,
    );
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 0,
    });
    restore();
    dispose();
  });

  it("populate an empty store like any first report", () => {
    const dispose = fake(reported(5));
    usage.report("pane-1", { agent: "fake", catchUp: true });
    dispose();
    expect(usage.getSnapshot().accounts.get("fake")).toBeDefined();
  });
});

describe("setAccount", () => {
  it("applies polled documents freshest-wins alongside pane reports", () => {
    usage.setAccount("kimi", {
      kind: "reported",
      windows: [],
      reportedAt: 10,
      sourcePaneId: "",
    });
    // An older poll result must not downgrade the account.
    usage.setAccount("kimi", {
      kind: "reported",
      windows: [],
      reportedAt: 3,
      sourcePaneId: "",
    });
    expect(usage.getSnapshot().accounts.get("kimi")).toMatchObject({
      reportedAt: 10,
    });
  });

  it("keeps a polled limit a pane's partial report says nothing about, until the next poll", () => {
    const week = { usedPct: 42, resetsAt: 900_000, windowMinutes: 10_080 };
    const month = { usedPct: 32, resetsAt: 9_000_000, windowMinutes: 43_200 };
    // The account read: a rolling week and a monthly allowance.
    usage.setAccount("fake", { kind: "reported", windows: [week, month], reportedAt: 100, sourcePaneId: "" });
    // Five seconds later a pane's session event: the week alone, partial.
    const dispose = fake({
      account: { kind: "reported", windows: [{ ...week, usedPct: 43 }], reportedAt: 105, sourcePaneId: "", partial: true },
      pane: null,
    });
    usage.report("pane-1", { agent: "fake" });
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 105,
      windows: [{ ...week, usedPct: 43 }, { ...month, readAt: 100 }],
    });
    // The next read is whole: whatever it leaves out is gone.
    usage.setAccount("fake", { kind: "reported", windows: [{ ...week, usedPct: 44 }], reportedAt: 160, sourcePaneId: "" });
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({ windows: [{ ...week, usedPct: 44 }] });
    dispose();
  });

  it("applies a poll that lands after a newer pane report, keeping the pane's fresher week", () => {
    const week = { usedPct: 42, resetsAt: 900_000, windowMinutes: 10_080 };
    const month = { usedPct: 32, resetsAt: 9_000_000, windowMinutes: 43_200 };
    // A session event of 102 arrives first; the poll sent at 100 answers after it.
    const dispose = fake({
      account: { kind: "reported", windows: [{ ...week, usedPct: 43 }], reportedAt: 102, sourcePaneId: "", partial: true },
      pane: null,
    });
    usage.report("pane-1", { agent: "fake" });
    usage.setAccount("fake", { kind: "reported", windows: [week, month], reportedAt: 100, sourcePaneId: "" });
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({
      reportedAt: 102,
      windows: [{ ...week, usedPct: 43 }, { ...month, readAt: 100 }],
    });
    dispose();
  });

  it("stamps each window with the latest its provider can have read it, over what a plugin says", () => {
    const week = { usedPct: 42, resetsAt: 900_000, windowMinutes: 10_080 };
    const month = { usedPct: 32, resetsAt: 9_000_000, windowMinutes: 43_200 };
    const windows = () => {
      const account = usage.getSnapshot().accounts.get("fake");
      return account?.kind === "reported" ? account.windows : null;
    };
    // A poll sent at 100 whose answer came back at 107.
    usage.setAccount("fake", { kind: "reported", windows: [{ ...week, readBy: 5 }, month], reportedAt: 100, sourcePaneId: "" }, 107);
    expect(windows()).toEqual([{ ...week, readBy: 107 }, { ...month, readBy: 107 }]);
    // A session's reading of 105: read when it says. A newer partial leaves
    // the month as its answer had it.
    const dispose = fake({
      account: { kind: "reported", windows: [{ ...week, usedPct: 43, readBy: 999 }], reportedAt: 105, sourcePaneId: "", partial: true },
      pane: null,
    });
    usage.report("pane-1", { agent: "fake" });
    expect(windows()).toEqual([{ ...week, usedPct: 43, readBy: 105 }, { ...month, readAt: 100, readBy: 107 }]);
    // A session's store swept at boot is a session's reading too.
    usage.setAccount("fake", { kind: "reported", windows: [{ ...week, usedPct: 44 }], reportedAt: 110, sourcePaneId: "" });
    expect(windows()).toEqual([{ ...week, usedPct: 44, readBy: 110 }]);
    dispose();
  });

  it("remembers a whole statement, so a late poll cannot bring back a removed limit", () => {
    const week = { usedPct: 42, resetsAt: 900_000, windowMinutes: 10_080 };
    const month = { usedPct: 99, resetsAt: 9_000_000, windowMinutes: 43_200 };
    usage.setAccount("fake", { kind: "reported", windows: [week, month], reportedAt: 90, sourcePaneId: "" });
    // The cap is lifted at 120; a poll sent at 100 still carried it.
    usage.setAccount("fake", { kind: "reported", windows: [week], reportedAt: 120, sourcePaneId: "" });
    usage.setAccount("fake", { kind: "reported", windows: [week, month], reportedAt: 100, sourcePaneId: "" });
    expect(usage.getSnapshot().accounts.get("fake")).toMatchObject({ reportedAt: 120, windows: [week] });
  });
});

describe("registerNormalizer", () => {
  it("unregisters only its own registration", () => {
    const first = usage.registerNormalizer("fake", () => null);
    const second = usage.registerNormalizer("fake", () => reported(9));
    first(); // stale dispose must not evict the replacement
    usage.report("pane-1", { agent: "fake" });
    expect(usage.getSnapshot().accounts.get("fake")).toBeDefined();
    second();
  });
});
