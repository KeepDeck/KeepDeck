import { describe, expect, it } from "vitest";
import {
  accountActivityStep,
  contextPct,
  gateAccountClaim,
  foldAccount,
  reportState,
  hydrateUsageCache,
  mergePaneReplay,
  mergePaneUsage,
  samePaneUsage,
  serializeUsageCache,
  windowExpired,
  windowObservation,
  type AccountState,
  type AccountUsage,
  type PaneUsage,
  type UsageWindow,
} from "./usage";
import type { ExtraUsage } from "@keepdeck/plugin-api";

/* The per-agent normalizers live (and are tested) with their plugins; this
 * file covers what no plugin decides — how reports combine. */

describe("foldAccount", () => {
  const at = (reportedAt: number): AccountUsage => ({
    kind: "reported",
    windows: [],
    reportedAt,
    sourcePaneId: "",
  });
  /** Fold a report into an account last stated whole at `statedAt`. */
  const fold = (current: AccountUsage | undefined, incoming: AccountUsage, statedAt = -Infinity) =>
    foldAccount(current && { account: current, statedAt }, reportState(incoming)).account;
  const week = { usedPct: 42, resetsAt: 900, windowMinutes: 10_080 };
  const month = { usedPct: 32, resetsAt: 9_000, windowMinutes: 43_200 };
  const report = (windows: UsageWindow[], reportedAt: number, partial = false): AccountUsage => ({
    kind: "reported",
    windows,
    reportedAt,
    sourcePaneId: "",
    ...(partial ? { partial: true as const } : {}),
  });

  it("prefers the newer report and keeps the incumbent on ties", () => {
    expect(fold(undefined, at(5))).toEqual(at(5));
    expect(fold(at(5), at(9))).toEqual(at(9));
    expect(fold(at(9), at(5))).toEqual(at(9));
    const incumbent = at(7);
    expect(fold(incumbent, at(7))).toBe(incumbent);
  });

  it("lets a newer partial report replace only the windows it names", () => {
    const read = report([week, month], 100);
    const live = (usedPct: number, reportedAt: number) => report([{ ...week, usedPct }], reportedAt, true);
    // The week moves; the month keeps its reading, and that reading's time.
    const merged = fold(read, live(43, 105), 100);
    expect(merged).toEqual({ ...report([{ ...week, usedPct: 43 }, { ...month, readAt: 100 }], 105) });
    // A second partial report keeps the month's own time, not the last report's.
    expect(fold(merged, live(44, 110), 100)).toMatchObject({ windows: [{ ...week, usedPct: 44 }, { ...month, readAt: 100 }] });
    // An older partial report changes nothing; a newer whole one replaces everything.
    expect(fold(read, live(43, 99), 100)).toBe(read);
    expect(fold(merged, report([{ ...week, usedPct: 45 }], 120), 100)).toEqual(report([{ ...week, usedPct: 45 }], 120));
  });

  it("takes from a poll answered after a newer partial report what only the poll knows", () => {
    // The poll was sent at 100 and answered after a session event of 102
    // had already moved the week: the poll's week is older, its month is
    // the only one there is.
    const live = report([{ ...week, usedPct: 43 }], 102, true);
    expect(fold(live, report([week, month], 100))).toEqual(report([{ ...week, usedPct: 43 }, { ...month, readAt: 100 }], 102));
    // And when the poll says the cap is gone, a cap read before it goes.
    const capped = fold(report([week, { ...month, usedPct: 99 }], 40), live, 40);
    expect(fold(capped, report([week], 100), 40)).toEqual(report([{ ...week, usedPct: 43 }], 102));
  });

  it("folds an account's Extra Usage by a window's rules, with its own reading time", () => {
    const wallet = (usedThisMonth: number): ExtraUsage => ({ currency: "USD", usedThisMonth, monthlyCap: null });
    const spending = (account: AccountUsage, extraUsage: ExtraUsage): AccountUsage =>
      account.kind === "reported" ? { ...account, extraUsage } : account;
    const extraOf = (account: AccountUsage) => (account.kind === "reported" ? account.extraUsage : undefined);
    // Whole at 100 with it; a partial at 120 leaves it out: it stands, read at 100.
    const kept = fold(spending(report([week], 100), wallet(5)), report([{ ...week, usedPct: 43 }], 120, true), 100);
    expect(kept).toMatchObject({ reportedAt: 120 });
    expect(extraOf(kept)).toEqual({ ...wallet(5), readAt: 100 });
    // A late whole report stamped 110 leaves it out, newer than its reading: it goes.
    expect(extraOf(fold(kept, report([week], 110), 100))).toBeUndefined();
    // One stamped 90, older than its reading, does not take it.
    expect(extraOf(fold(kept, report([week], 90), 100))).toEqual({ ...wallet(5), readAt: 100 });
    // A newer reading replaces it; an older one does not.
    expect(extraOf(fold(kept, spending(report([], 130, true), wallet(7)), 100))).toEqual(wallet(7));
    expect(extraOf(fold(kept, spending(report([], 95, true), wallet(7)), 100))).toEqual({ ...wallet(5), readAt: 100 });
    // Sent alone, it joins when read after the account was last stated whole…
    expect(extraOf(fold(report([week], 100), spending(report([], 105, true), wallet(2)), 100))).toEqual(wallet(2));
    // …and not when a whole statement since has left it out.
    const stated = report([week], 120);
    expect(fold(stated, spending(report([], 110, true), wallet(2)), 120)).toBe(stated);
  });

  it("lets no late report bring back what a newer whole one removed", () => {
    // Stated whole at 120 without the month; a poll sent at 100 lands late.
    const now = report([{ ...week, usedPct: 44 }], 120);
    expect(fold(now, report([week, month], 100), 120)).toBe(now);
    expect(fold(now, report([{ ...month, windowMinutes: 300 }], 110, true), 120)).toBe(now);
  });

  it("dates the account's whole statement by whole reports alone", () => {
    const stated = (account: AccountUsage, statedAt: number) => ({ account, statedAt });
    expect(foldAccount(undefined, reportState(report([week], 100, true)))).toEqual({ account: report([week], 100), statedAt: -Infinity });
    expect(foldAccount(undefined, reportState(report([week], 100))).statedAt).toBe(100);
    expect(foldAccount(stated(report([week], 100), 100), reportState(report([week], 90))).statedAt).toBe(100);
    expect(foldAccount(stated(report([week, month], 100), 100), reportState(report([week], 110, true))).statedAt).toBe(100);
    // A whole report older than the account's windows still dates the
    // statement — and that alone is a change worth keeping.
    const fresher = stated(report([{ ...week, usedPct: 44 }], 120), 80);
    const late = foldAccount(fresher, reportState(report([week], 100)));
    expect(late).toEqual(stated(fresher.account, 100));
    expect(late.account).toBe(fresher.account);
    // Nothing moved at all: the very same state.
    expect(foldAccount(fresher, reportState(report([week], 70)))).toBe(fresher);
  });

  it("folds a restored state by the same rules, whichever lands first", () => {
    const five = { usedPct: 3, resetsAt: 800, windowMinutes: 300 };
    // A replayed 5h reading at 80, and a cache stating at 100 that the
    // account had the week alone, its week read at 120.
    const replayed = reportState(report([five], 80, true));
    const restored = { account: report([{ ...week, usedPct: 44 }], 120), statedAt: 100 };
    const either = [foldAccount(foldAccount(undefined, replayed), restored), foldAccount(foldAccount(undefined, restored), replayed)];
    for (const state of either) expect(state).toEqual(restored);
    // A restored reading older than the one already held does not replace it.
    const held = foldAccount(undefined, reportState(report([{ ...week, usedPct: 90 }], 90)));
    const stale = { account: report([{ ...week, usedPct: 40, readAt: 40 }], 120), statedAt: 40 };
    expect(foldAccount(held, stale).account).toMatchObject({ windows: [{ usedPct: 90, readAt: 90 }], reportedAt: 120 });
  });

  it("tells apart windows that share a length and a scope by their order, and only when it can", () => {
    // Two duration-less windows of one account, each with its own reset.
    const plan = (usedPct: number, resetsAt: number): UsageWindow => ({ usedPct, resetsAt, windowMinutes: null });
    const read = report([plan(12, 1_000), plan(67, 2_000)], 100);
    // Naming both, each replaces its own.
    expect(fold(read, report([plan(13, 1_000), plan(68, 2_000)], 110, true), 100)).toEqual(
      report([plan(13, 1_000), plan(68, 2_000)], 110),
    );
    // Naming one of the two, a partial report cannot say which it read —
    // here the second, which order alone would take for the first. Both
    // stand as read; the next report that names both settles them.
    expect(fold(read, report([plan(68, 2_000)], 110, true), 100)).toEqual(
      report([{ ...plan(12, 1_000), readAt: 100 }, { ...plan(67, 2_000), readAt: 100 }], 110),
    );
    // A whole report says what there is, so its one window is all there is.
    expect(fold(read, report([plan(68, 2_000)], 110), 100)).toEqual(report([plan(68, 2_000)], 110));
    // A kind the account does not hold yet joins as reported.
    const week: UsageWindow = { usedPct: 5, resetsAt: 3_000, windowMinutes: 10_080 };
    expect(fold(read, report([week], 110, true), 100)).toEqual(
      report([{ ...plan(12, 1_000), readAt: 100 }, { ...plan(67, 2_000), readAt: 100 }, week], 110),
    );
  });

  // codex names its meters; a window naming one is that meter's.
  const named = (meter: string, usedPct: number, windowMinutes: number | null = null): UsageWindow => ({
    usedPct,
    resetsAt: 1_000,
    windowMinutes,
    meter,
  });

  it("tells a window naming its meter by it, whatever its length or its order", () => {
    // The finding: the duration-less pair, then a partial naming only the
    // secondary. Its own reading replaces, and the primary stands.
    const pair = report([named("codex/primary", 12), named("codex/secondary", 67)], 100);
    expect(fold(pair, report([named("codex/secondary", 68)], 110, true), 100)).toEqual(
      report([{ ...named("codex/primary", 12), readAt: 100 }, named("codex/secondary", 68)], 110),
    );
    // A poll said 300 minutes; a session's event says none. One limit, so
    // the newer reading replaces it — never two primaries on screen.
    const polled = report([named("codex/primary", 40, 300)], 100);
    expect(fold(polled, report([named("codex/primary", 45)], 110, true), 100)).toEqual(report([named("codex/primary", 45)], 110));
    // A meter not held yet joins, beside an account held in meters.
    expect(fold(polled, report([named("codex/secondary", 5)], 110, true), 100)).toEqual(
      report([{ ...named("codex/primary", 40, 300), readAt: 100 }, named("codex/secondary", 5)], 110),
    );
  });

  it("never retires a reading by the form of a report: a window held by order goes by its own time", () => {
    // Cached before codex named meters: its pair, told by order.
    const plan = (usedPct: number): UsageWindow => ({ usedPct, resetsAt: 1_000, windowMinutes: null });
    const cached = report([plan(12), plan(67)], 100);
    // A partial report cannot say which of them its meter is: it waits, and
    // nothing is shown twice or renamed.
    expect(fold(cached, report([named("codex/secondary", 68)], 110, true), 100)).toEqual(
      report([{ ...plan(12), readAt: 100 }, { ...plan(67), readAt: 100 }], 110),
    );
    // A whole report in meters newer than the pair leaves it out: it goes.
    expect(fold(cached, report([named("codex/secondary", 68)], 150), 100)).toEqual(report([named("codex/secondary", 68)], 150));
    // Read after that report, the pair stands beside the meter until a whole
    // report newer than it says otherwise.
    const later = report([plan(12), plan(67)], 200);
    const beside = report([plan(12), plan(67), { ...named("codex/secondary", 68), readAt: 150 }], 200);
    expect(fold(later, report([named("codex/secondary", 68)], 150), 100)).toEqual(beside);
    expect(fold(beside, report([named("codex/secondary", 70)], 250), 150)).toEqual(report([named("codex/secondary", 70)], 250));
    // Stated whole after that report, it erases nothing: the meter is late.
    expect(fold(later, report([named("codex/secondary", 68)], 150), 200)).toEqual(later);
  });

  it("keeps a live reading told by order whatever the order its reports arrive in", () => {
    const chain = (...reports: AccountUsage[]) =>
      reports.reduce<AccountState | undefined>((state, next) => foldAccount(state, reportState(next)), undefined)?.account;
    const week: UsageWindow = { usedPct: 5, resetsAt: 3_000, windowMinutes: 10_080 };
    const weekly = report([week], 200, true);
    // A named limit and a week told by order: a late whole report of the
    // named one leaves the week, read after it, standing.
    const first = report([named("codex/primary", 10, 300)], 100);
    const second = report([named("codex/primary", 12, 300)], 150);
    expect(chain(first, weekly, second)).toEqual(chain(first, second, weekly));
    expect(chain(first, weekly, second)).toMatchObject({ windows: [named("codex/primary", 12, 300), week] });
    // Nor does a roster told wholly by order stand for a cache: a week read
    // live beside nothing stays when a named limit's whole report is late.
    for (const order of [[report([], 100), weekly, second], [report([], 100), second, weekly]]) {
      expect(chain(...order)).toMatchObject({ windows: expect.arrayContaining([week, expect.objectContaining(named("codex/primary", 12, 300))]) });
    }
  });

  it("takes a new meter from a partial report beside any account but one held wholly by order", () => {
    // Beside a roster named in part, the meter is no window held by order.
    const week: UsageWindow = { usedPct: 5, resetsAt: 3_000, windowMinutes: 10_080 };
    const mixed = report([named("codex/primary", 10, 300), week], 100);
    expect(fold(mixed, report([named("codex/secondary", 5)], 110, true), 100)).toMatchObject({
      windows: [named("codex/primary", 10, 300), week, named("codex/secondary", 5)],
    });
    // Nor beside an account with no limits held.
    expect(fold(report([], 100), report([named("codex/secondary", 5)], 110, true), 100)).toEqual(
      report([named("codex/secondary", 5)], 110),
    );
  });

  it("places no window whose meter cannot be told, and states nothing whole by such a report", () => {
    const held = report([named("codex/primary", 80)], 100);
    // Two windows claim one meter: neither is placed, and a report that
    // dropped what it could not place no longer says the roster is whole.
    expect(fold(held, report([named("codex/primary", 20), named("codex/primary", 25)], 110), 100)).toEqual(
      report([{ ...named("codex/primary", 80), readAt: 100 }], 110),
    );
    // A meter that is no usable string goes the same way, and throws nothing
    // — what a plugin hands over at run time, whatever its types said.
    const numbered: UsageWindow = { usedPct: 20, resetsAt: 1_000, windowMinutes: null };
    Reflect.set(numbered, "meter", 42);
    expect(fold(held, report([named("codex/secondary", 5), numbered], 110), 100)).toEqual(
      report([{ ...named("codex/primary", 80), readAt: 100 }, named("codex/secondary", 5)], 110),
    );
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
      // A calendar month keeps where its period began across a restart, and
      // where its use went.
      {
        usedPct: 3,
        resetsAt: 1_798_761_600_000,
        startsAt: 1_796_083_200_000,
        windowMinutes: 43_200,
        parts: [
          { name: "kimi", usedPct: 1 },
          { name: "code", usedPct: 2 },
        ],
      },
      // A window a partial report left alone keeps when it was read.
      { usedPct: 20, resetsAt: null, windowMinutes: null, scope: "quota", readAt: 1_738_390_000_000 },
      // A window keeps the meter it is told by, and how late it can have
      // been read.
      { usedPct: 7, resetsAt: null, windowMinutes: null, meter: "codex/secondary", readBy: 1_738_400_007_000 },
    ],
    reportedAt: 1_738_400_000_000,
    sourcePaneId: "pane-7",
    // Extra Usage keeps its amounts, and when it was read.
    extraUsage: { currency: "CNY", usedThisMonth: 50, monthlyCap: null, balance: 100, readAt: 1_738_390_000_000 },
  };

  it("round-trips accounts with when they were stated whole, blanking the pane attribution", () => {
    const statedAt = reported.reportedAt - 20_000;
    const json = serializeUsageCache(new Map([["claude", { account: reported, statedAt }]]));
    expect(hydrateUsageCache(json).get("claude")).toEqual({ account: { ...reported, sourcePaneId: "" }, statedAt });
    // Never stated whole stays never, across the restart.
    const never = serializeUsageCache(new Map([["claude", { account: reported, statedAt: -Infinity }]]));
    expect(hydrateUsageCache(never).get("claude")?.statedAt).toBe(-Infinity);
  });

  it("reads an entry written before windows said where their period began", () => {
    const json = JSON.stringify({
      version: 1,
      accounts: { codex: { kind: "reported", reportedAt: 5, windows: [{ usedPct: 3, resetsAt: 9, windowMinutes: 43_200 }] } },
    });
    const back = hydrateUsageCache(json).get("codex");
    expect(back?.account.kind === "reported" ? back.account.windows : null).toEqual([{ usedPct: 3, resetsAt: 9, windowMinutes: 43_200 }]);
    // Nor when its windows were last stated whole: as whole as its newest report.
    expect(back?.statedAt).toBe(5);
  });

  it("drops damaged entries individually and survives garbage", () => {
    const json = JSON.stringify({
      version: 1,
      accounts: {
        good: { kind: "reported", reportedAt: 5, windows: [{ usedPct: 120 }] },
        // A part that does not read goes alone; parts all gone, none stay.
        parts: {
          kind: "reported",
          reportedAt: 5,
          windows: [
            { usedPct: 9, parts: [{ name: "code", usedPct: 140 }, { name: "", usedPct: 1 }, { name: "kimi" }, 3] },
            { usedPct: 9, parts: [{ usedPct: 1 }] },
            { usedPct: 9, parts: "kimi" },
          ],
        },
        // An account with no limits is a state, not damage.
        noWindows: { kind: "reported", reportedAt: 5, windows: [] },
        // Extra Usage that does not read goes alone; the windows stay.
        badExtra: { kind: "reported", reportedAt: 5, windows: [{ usedPct: 9 }], extraUsage: { currency: "", usedThisMonth: 1, monthlyCap: null } },
        capless: { kind: "reported", reportedAt: 5, windows: [{ usedPct: 9 }], extraUsage: { currency: "USD", usedThisMonth: 1 } },
        badPct: { kind: "reported", reportedAt: 5, windows: [{ usedPct: "x" }] },
        // A window whose meter does not read names no window to place.
        badMeter: { kind: "reported", reportedAt: 5, windows: [{ usedPct: 9, meter: "" }, { usedPct: 8, meter: 3 }] },
        oneBadMeter: { kind: "reported", reportedAt: 5, windows: [{ usedPct: 9, meter: "a\u0000b" }, { usedPct: 8 }] },
        unavailable: { kind: "unavailable", reason: "api-key", reportedAt: 5 },
        junk: 7,
      },
    });
    const back = hydrateUsageCache(json);
    expect([...back.keys()]).toEqual(["good", "parts", "noWindows", "badExtra", "capless", "oneBadMeter"]);
    expect(back.get("oneBadMeter")?.account).toMatchObject({ windows: [{ usedPct: 8 }] });
    for (const provider of ["badExtra", "capless"]) {
      expect(back.get(provider)?.account).toEqual({ kind: "reported", reportedAt: 5, sourcePaneId: "", windows: [{ usedPct: 9, resetsAt: null, windowMinutes: null }] });
    }
    expect(back.get("parts")?.account).toMatchObject({
      windows: [{ usedPct: 9, parts: [{ name: "code", usedPct: 100 }] }, { usedPct: 9 }, { usedPct: 9 }],
    });
    const partsAccount = back.get("parts")?.account;
    expect(partsAccount?.kind === "reported" ? partsAccount.windows.map((window) => "parts" in window) : null).toEqual([true, false, false]);
    expect(back.get("good")?.account).toMatchObject({
      kind: "reported",
      windows: [{ usedPct: 100, resetsAt: null, windowMinutes: null }],
    });
    expect(hydrateUsageCache("not json").size).toBe(0);
    expect(hydrateUsageCache("{}").size).toBe(0);
  });

  it("states no set whole by an entry that lost a window, and keeps the ones that read", () => {
    const meter = (name: string, usedPct: number) => ({ usedPct, resetsAt: 1_000, windowMinutes: null, meter: name });
    const json = JSON.stringify({
      version: 1,
      accounts: { codex: { kind: "reported", reportedAt: 200, statedAt: 200, windows: [meter("codex/primary", 9), { ...meter("", 8), meter: 42 }] } },
    });
    const restored = hydrateUsageCache(json).get("codex");
    expect(restored).toMatchObject({ statedAt: -Infinity, account: { windows: [meter("codex/primary", 9)] } });
    // Restored over a live roster, it takes no window it lost for one left out.
    const live: AccountState = {
      account: { kind: "reported", reportedAt: 150, sourcePaneId: "", windows: [meter("codex/secondary", 5)] },
      statedAt: 150,
    };
    expect(restored && foldAccount(live, restored).account).toMatchObject({
      windows: [{ ...meter("codex/secondary", 5), readAt: 150 }, meter("codex/primary", 9)],
    });
  });
});

describe("windowObservation", () => {
  const account = { reportedAt: 1_000 };
  const window = (over: Partial<UsageWindow> = {}): UsageWindow => ({ usedPct: 5, resetsAt: null, windowMinutes: 300, ...over });

  it("is when a window was read and how long after that its provider can still have looked", () => {
    // A poll sent at 1 000 and answered at 1 400; one a partial left alone.
    expect(windowObservation(account, window({ readBy: 1_400 }), 5_000)).toEqual({ reportedAt: 1_000, flightMs: 400 });
    expect(windowObservation(account, window({ readAt: 600, readBy: 700 }), 5_000)).toEqual({ reportedAt: 600, flightMs: 100 });
    // A window whose timing was never kept has no flight.
    expect(windowObservation(account, window(), 5_000)).toEqual({ reportedAt: 1_000 });
    // Read by a moment before its stamp — admitted by receipt — read then.
    expect(windowObservation(account, window({ readBy: 800 }), 5_000)).toEqual({ reportedAt: 800, flightMs: 0 });
  });

  it("reads nothing after now: a stamp the clock has not reached is taken as now", () => {
    expect(windowObservation({ reportedAt: 6_000 }, window({ readBy: 6_500 }), 5_000)).toEqual({ reportedAt: 5_000, flightMs: 0 });
    expect(windowObservation(account, window({ readBy: 9_000 }), 5_000)).toEqual({ reportedAt: 1_000, flightMs: 4_000 });
    expect(windowObservation({ reportedAt: 6_000 }, window(), 5_000)).toEqual({ reportedAt: 5_000 });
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
