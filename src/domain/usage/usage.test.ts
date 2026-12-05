import { describe, expect, it } from "vitest";
import {
  accountActivityStep,
  contextPct,
  gateAccountClaim,
  freshest,
  hydrateUsageCache,
  mergePaneReplay,
  mergePaneUsage,
  samePaneUsage,
  serializeUsageCache,
  windowExpired,
  type AccountUsage,
  type PaneUsage,
} from "./usage";

/* The per-agent normalizers live (and are tested) with their plugins; this
 * file covers what no plugin decides — how reports combine. */

describe("freshest", () => {
  const at = (reportedAt: number): AccountUsage => ({
    kind: "reported",
    windows: [],
    reportedAt,
    sourcePaneId: "",
  });

  it("prefers the newer report and keeps the incumbent on ties", () => {
    expect(freshest(undefined, at(5))).toEqual(at(5));
    expect(freshest(at(5), at(9))).toEqual(at(9));
    expect(freshest(at(9), at(5))).toEqual(at(9));
    const incumbent = at(7);
    expect(freshest(incumbent, at(7))).toBe(incumbent);
  });

  it("lets a newer partial report replace only the windows it names", () => {
    const week = { usedPct: 42, resetsAt: 900, windowMinutes: 10_080 };
    const month = { usedPct: 32, resetsAt: 9_000, windowMinutes: 43_200 };
    const read: AccountUsage = { kind: "reported", windows: [week, month], reportedAt: 100, sourcePaneId: "" };
    const live = (usedPct: number, reportedAt: number): AccountUsage => ({
      kind: "reported", windows: [{ ...week, usedPct }], reportedAt, sourcePaneId: "", partial: true,
    });
    // The week moves; the month keeps its reading, and that reading's time.
    const merged = freshest(read, live(43, 105));
    expect(merged).toMatchObject({ reportedAt: 105, windows: [{ ...week, usedPct: 43 }, { ...month, readAt: 100 }] });
    // A second partial report keeps the month's own time, not the last report's.
    expect(freshest(merged, live(44, 110))).toMatchObject({ windows: [{ ...week, usedPct: 44 }, { ...month, readAt: 100 }] });
    // An older partial report changes nothing; a full one replaces everything.
    expect(freshest(read, live(43, 99))).toBe(read);
    const full: AccountUsage = { kind: "reported", windows: [{ ...week, usedPct: 45 }], reportedAt: 120, sourcePaneId: "" };
    expect(freshest(merged, full)).toBe(full);
  });
});

describe("accountActivityStep", () => {
  const seen = (costUsd: number, apiDurationMs: number, sessionId = "s") => ({
    sessionId,
    costUsd,
    apiDurationMs,
  });

  it("takes a first sighting or a new session as the baseline, counting neither", () => {
    expect(accountActivityStep(undefined, seen(1, 100))).toEqual({
      baseline: seen(1, 100),
      counts: false,
    });
    expect(accountActivityStep(seen(1, 100), seen(5, 900, "other"))).toEqual({
      baseline: seen(5, 900, "other"),
      counts: false,
    });
  });

  it("counts when either counter rises and neither falls", () => {
    expect(accountActivityStep(seen(1, 100), seen(1.5, 200))).toEqual({
      baseline: seen(1.5, 200),
      counts: true,
    });
    // A zero-cost call still costs API time.
    expect(accountActivityStep(seen(1, 100), seen(1, 150)).counts).toBe(true);
  });

  it("holds an echo — both counters unchanged", () => {
    expect(accountActivityStep(seen(1, 100), seen(1, 100))).toEqual({
      baseline: seen(1, 100),
      counts: false,
    });
  });

  it("holds a lower or mixed pair and restarts the baseline from it", () => {
    // Counters that restart under the same session (a restore, a same-id
    // resume) must not silence the pane until they pass the old peak.
    const restarted = accountActivityStep(seen(5, 9_000), seen(0.1, 50));
    expect(restarted).toEqual({ baseline: seen(0.1, 50), counts: false });
    expect(accountActivityStep(restarted.baseline, seen(0.2, 80)).counts).toBe(true);
    expect(accountActivityStep(seen(2, 200), seen(3, 150))).toEqual({
      baseline: seen(3, 150),
      counts: false,
    });
    // Either counter falling is enough — cost alone, API time even rising.
    expect(accountActivityStep(seen(2, 200), seen(1, 300))).toEqual({
      baseline: seen(1, 300),
      counts: false,
    });
  });

  it("holds a report with no witness and leaves the baseline alone", () => {
    expect(accountActivityStep(seen(1, 100), null)).toEqual({
      baseline: seen(1, 100),
      counts: false,
    });
    expect(accountActivityStep(undefined, null)).toEqual({
      baseline: undefined,
      counts: false,
    });
  });
});

describe("gateAccountClaim", () => {
  const witness = (costUsd: number) => ({ sessionId: "s", costUsd, apiDurationMs: 0 });
  const claim: AccountUsage = {
    kind: "reported",
    windows: [{ usedPct: 67, resetsAt: null, windowMinutes: 10_080 }],
    reportedAt: 5,
    sourcePaneId: "",
  };
  const live = { catchUp: false, receivedAt: 900 };

  it("passes an ungated claim through on its own timestamp", () => {
    expect(gateAccountClaim(undefined, { account: claim }, live)).toEqual({
      baseline: undefined,
      account: claim,
    });
  });

  it("dates a counted claim by receipt, never by the envelope", () => {
    const gated = gateAccountClaim(
      witness(1),
      { account: claim, accountActivity: witness(2) },
      live,
    );
    expect(gated).toEqual({
      baseline: witness(2),
      account: { ...claim, reportedAt: 900 },
    });
  });

  it("holds a claim without activity, and a replay without touching the witness", () => {
    expect(
      gateAccountClaim(witness(1), { account: claim, accountActivity: witness(1) }, live)
        .account,
    ).toBeNull();
    expect(
      gateAccountClaim(
        witness(1),
        { account: claim, accountActivity: witness(5) },
        { catchUp: true, receivedAt: 900 },
      ),
    ).toEqual({ baseline: witness(1), account: null });
  });
});

describe("samePaneUsage", () => {
  const reading: PaneUsage = {
    agent: "claude",
    sessionId: "s-1",
    sequence: 3,
    context: { usedPct: 40, windowTokens: 200_000 },
    reportedAt: 7,
  };

  it("holds for a reading restated as a new object, an undefined field as an absent one", () => {
    expect(
      samePaneUsage(reading, {
        ...reading,
        context: { ...reading.context, usedTokens: undefined },
      }),
    ).toBe(true);
  });

  it("fails on any field, however deep", () => {
    for (const changed of [
      { ...reading, reportedAt: 8 },
      { ...reading, sequence: 4 },
      { ...reading, sessionId: "s-2" },
      { ...reading, context: { ...reading.context, usedPct: 41 } },
      { ...reading, context: { ...reading.context, usedTokens: 1 } },
    ]) {
      expect(samePaneUsage(reading, changed)).toBe(false);
      expect(samePaneUsage(changed, reading)).toBe(false);
    }
  });
});

describe("mergePaneUsage", () => {
  it("lets partial reports complete each other, incoming fields winning", () => {
    const identified: PaneUsage = { agent: "claude", sessionId: "s-1", reportedAt: 1 };
    const numbers: PaneUsage = {
      agent: "claude",
      context: { usedPct: 40, windowTokens: 258_400 },
      reportedAt: 2,
    };
    expect(mergePaneUsage(identified, numbers)).toEqual({
      agent: "claude",
      sessionId: "s-1",
      context: { usedPct: 40, windowTokens: 258_400 },
      reportedAt: 2,
    });
  });

  it("merges the context bag field-wise — kimi splits window from tokens", () => {
    const windowOnly: PaneUsage = {
      agent: "kimi",
      context: { windowTokens: 1_048_576 },
      reportedAt: 1,
    };
    const tokensOnly: PaneUsage = {
      agent: "kimi",
      context: { usedTokens: 42_100 },
      reportedAt: 2,
    };
    expect(mergePaneUsage(windowOnly, tokensOnly)).toEqual({
      agent: "kimi",
      context: { windowTokens: 1_048_576, usedTokens: 42_100 },
      reportedAt: 2,
    });
  });

  it("keeps the instant with the payload it describes", () => {
    // An out-of-order delivery does walk `reportedAt` backwards, and taking
    // the max here was tried and reverted: this field answers WHEN THIS
    // OBSERVATION HAPPENED, so a max stamps a stale payload with a fresh
    // instant. The reader that wants "newest" keeps its own max (see
    // activityWitness.test.ts).
    const newer: PaneUsage = { agent: "claude", context: { windowTokens: 200_000 }, reportedAt: 200 };
    const older: PaneUsage = { agent: "claude", context: { usedPct: 3 }, reportedAt: 150 };
    expect(mergePaneUsage(newer, older)).toEqual({
      agent: "claude",
      context: { windowTokens: 200_000, usedPct: 3 },
      reportedAt: 150,
    });
  });

  it("replaces wholesale when the pane changed agents", () => {
    const codex: PaneUsage = { agent: "codex", context: { usedPct: 9 }, reportedAt: 1 };
    const claude: PaneUsage = { agent: "claude", reportedAt: 2 };
    expect(mergePaneUsage(codex, claude)).toBe(claude);
    expect(mergePaneUsage(undefined, claude)).toBe(claude);
  });

  it("replaces wholesale when an identified session changes", () => {
    const oldSession: PaneUsage = {
      agent: "opencode",
      sessionId: "session-old",
      sequence: 12,
      context: { usedTokens: 90_000, windowTokens: 200_000 },
      reportedAt: 1,
    };
    const newSession: PaneUsage = {
      agent: "opencode",
      sessionId: "session-new",
      sequence: 1,
      reportedAt: 2,
    };

    expect(mergePaneUsage(oldSession, newSession)).toBe(newSession);
  });

  it("rejects an older sequence inside the same session", () => {
    const current: PaneUsage = {
      agent: "opencode",
      sessionId: "session-1",
      sequence: 3,
      context: { usedTokens: 300 },
      reportedAt: 3,
    };
    const delayed: PaneUsage = {
      agent: "opencode",
      sessionId: "session-1",
      sequence: 2,
      context: { usedTokens: 200 },
      reportedAt: 4,
    };

    expect(mergePaneUsage(current, delayed)).toBe(current);
  });
});

describe("mergePaneReplay", () => {
  it("fills live gaps while preserving live fields and context", () => {
    const replay: PaneUsage = {
      agent: "claude",
      sequence: 4,
      context: { usedTokens: 120, windowTokens: 100_000 },
      reportedAt: 1,
    };
    const live: PaneUsage = {
      agent: "claude",
      sessionId: "session-1",
      context: { windowTokens: 200_000 },
      reportedAt: 2,
    };

    expect(mergePaneReplay(live, replay)).toEqual({
      ...live,
      sequence: 4,
      context: { usedTokens: 120, windowTokens: 200_000 },
    });
  });

  it("ignores replay from another agent", () => {
    const live = { agent: "codex", reportedAt: 2 };
    expect(
      mergePaneReplay(live, { agent: "claude", reportedAt: 1 }),
    ).toBe(live);
  });
});

describe("contextPct", () => {
  it("resolves whichever terms the CLI spoke", () => {
    expect(contextPct({ usedPct: 62 })).toBe(62);
    expect(contextPct({ usedTokens: 262_144, windowTokens: 1_048_576 })).toBe(25);
    expect(contextPct({ usedTokens: 2_000_000, windowTokens: 1_048_576 })).toBe(100);
  });

  it("stays undefined while a half is missing", () => {
    expect(contextPct(undefined)).toBeUndefined();
    expect(contextPct({ usedTokens: 42 })).toBeUndefined();
    expect(contextPct({ windowTokens: 1000 })).toBeUndefined();
    expect(contextPct({ usedTokens: 42, windowTokens: 0 })).toBeUndefined();
  });
});

describe("usage cache", () => {
  const reported: AccountUsage = {
    kind: "reported",
    windows: [
      { usedPct: 42, resetsAt: 1_738_425_600_000, windowMinutes: 300 },
      // A calendar month keeps where its period began across a restart.
      { usedPct: 3, resetsAt: 1_798_761_600_000, startsAt: 1_796_083_200_000, windowMinutes: 43_200 },
      // A window a partial report left alone keeps when it was read.
      { usedPct: 20, resetsAt: null, windowMinutes: null, scope: "quota", readAt: 1_738_390_000_000 },
    ],
    reportedAt: 1_738_400_000_000,
    sourcePaneId: "pane-7",
  };

  it("round-trips accounts, blanking the pane attribution", () => {
    const json = serializeUsageCache(new Map([["claude", reported]]));
    const back = hydrateUsageCache(json);
    expect(back.get("claude")).toEqual({
      ...reported,
      sourcePaneId: "",
    });
  });

  it("reads an entry written before windows said where their period began", () => {
    const json = JSON.stringify({
      version: 1,
      accounts: { codex: { kind: "reported", reportedAt: 5, windows: [{ usedPct: 3, resetsAt: 9, windowMinutes: 43_200 }] } },
    });
    const back = hydrateUsageCache(json).get("codex");
    expect(back?.kind === "reported" ? back.windows : null).toEqual([{ usedPct: 3, resetsAt: 9, windowMinutes: 43_200 }]);
  });

  it("drops damaged entries individually and survives garbage", () => {
    const json = JSON.stringify({
      version: 1,
      accounts: {
        good: { kind: "reported", reportedAt: 5, windows: [{ usedPct: 120 }] },
        noWindows: { kind: "reported", reportedAt: 5, windows: [] },
        badPct: { kind: "reported", reportedAt: 5, windows: [{ usedPct: "x" }] },
        unavailable: { kind: "unavailable", reason: "api-key", reportedAt: 5 },
        junk: 7,
      },
    });
    const back = hydrateUsageCache(json);
    expect([...back.keys()]).toEqual(["good"]);
    expect(back.get("good")?.kind === "reported").toBe(true);
    if (back.get("good")?.kind === "reported") {
      expect(back.get("good")).toMatchObject({
        windows: [{ usedPct: 100, resetsAt: null, windowMinutes: null }],
      });
    }
    expect(hydrateUsageCache("not json").size).toBe(0);
    expect(hydrateUsageCache("{}").size).toBe(0);
  });
});

describe("windowExpired", () => {
  it("expires only once the reset instant passes", () => {
    const window = { usedPct: 50, resetsAt: 1000, windowMinutes: 300 };
    expect(windowExpired(window, 999)).toBe(false);
    expect(windowExpired(window, 1000)).toBe(true);
    expect(windowExpired({ ...window, resetsAt: null }, 5000)).toBe(false);
  });
});
