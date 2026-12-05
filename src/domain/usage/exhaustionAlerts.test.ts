import { describe, expect, it } from "vitest";
import { foldExhaustionAlerts, type ExhaustionAlerts } from "./exhaustionAlerts";
import { accountWindowKeys, type WindowReport } from "./reportJournal";
import type { AccountUsage, UsageWindow } from "./usage";
import { windowForecast } from "./windowForecast";

import {
  FIVE_H,
  TEST_NOW,
  windowReport as report,
} from "./reportJournal.testSupport";
import { present } from "@keepdeck/plugin-api/testing";

const NOW = TEST_NOW;
const MIN = 60_000;

/** A steady ramp ending `endAgoMin` minutes before NOW at `lastPct`. */
const ramp = (
  pctPerMin: number,
  lastPct: number,
  endAgoMin = 0,
  over: Partial<WindowReport> = {},
): WindowReport[] =>
  Array.from({ length: 5 }, (_, index) => {
    const minutesAgo = endAgoMin + (4 - index) * 10;
    return report({
      reportedAt: NOW - minutesAgo * MIN,
      usedPct: lastPct - pctPerMin * (minutesAgo - endAgoMin),
      ...over,
    });
  });

const accountsOf = (
  windows: UsageWindow[],
  agent = "claude",
  reportedAt = NOW - MIN,
): Map<string, AccountUsage> =>
  new Map([
    [
      agent,
      { kind: "reported", windows, reportedAt, sourcePaneId: "p" },
    ],
  ]);

const keyOf = (windows: UsageWindow[], agent = "claude") =>
  present(accountWindowKeys(agent, windows).get(windows[0]), "the first window's key").key;

const seriesOf = (
  windows: UsageWindow[],
  reports: WindowReport[],
  agent = "claude",
) => new Map([[keyOf(windows, agent), reports]]);

// Verdict recipes (through the real forecast): 1%/min on 12% left → out in
// ~12m = critical; 0.29%/min → out in ~41m... beyond an hour? no: 12/0.29 ≈
// 41m — still critical. Warn needs out >1h away yet before the reset:
// 0.15%/min → 80m. Ok: 0.05%/min → 240m, past the 155m reset. The recipes
// are PINNED against the real forecast below, so a moved threshold fails
// there instead of silently degrading a test into a duplicate.
const CRITICAL = () => ramp(1, 88);
const WARN = () => ramp(0.15, 88);
const OK = () => ramp(0.05, 88);
/** The record a FIVE_H alarm fires and holds with. */
const FIVE_H_RESETS_AT = present(FIVE_H.resetsAt, "the five-hour window's reset time");
const FIRED_88 = { resetsAt: FIVE_H.resetsAt, usedPct: 88 };

describe("foldExhaustionAlerts", () => {
  const NONE: ExhaustionAlerts = new Map();

  it("keeps the verdict recipes honest against the real forecast", () => {
    // A moved HOUR_MS or margin must fail HERE — not by silently turning
    // the hold-through-warn test into a duplicate still-critical test.
    expect(windowForecast(CRITICAL(), FIVE_H, NOW)).toMatchObject({
      kind: "out",
      level: "critical",
    });
    expect(windowForecast(WARN(), FIVE_H, NOW)).toMatchObject({
      kind: "out",
      level: "warn",
    });
    expect(windowForecast(OK(), FIVE_H, NOW).kind).toBe("lasts");
  });

  it("fires on ENTERING critical and holds silent while it lasts", () => {
    const windows = [FIVE_H];
    const first = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(first.notices).toHaveLength(1);
    const second = foldExhaustionAlerts(
      first.alerts,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(second.notices).toHaveLength(0);
    // The instance identity is the window's own values, tracked fold
    // over fold.
    expect(second.alerts.get(keyOf(windows))).toEqual(FIRED_88);
  });

  it("stays quiet on warn and ok verdicts", () => {
    const windows = [FIVE_H];
    for (const series of [WARN(), OK()]) {
      const { alerts, notices } = foldExhaustionAlerts(
        NONE,
        accountsOf(windows),
        seriesOf(windows, series),
        NOW,
      );
      expect(notices).toHaveLength(0);
      expect(alerts.size).toBe(0);
    }
  });

  it("holds a fired alarm through warn — de-escalation is not recovery", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    const eased = foldExhaustionAlerts(
      fired.alerts,
      accountsOf(windows),
      seriesOf(windows, WARN()),
      NOW,
    );
    expect(eased.notices).toHaveLength(0);
    expect(eased.alerts.get(keyOf(windows))).toEqual(FIRED_88);
    const reCritical = foldExhaustionAlerts(
      eased.alerts,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(reCritical.notices).toHaveLength(0); // same instance — one alarm
  });

  it("re-arms on a real recovery to ok", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    const recovered = foldExhaustionAlerts(
      fired.alerts,
      accountsOf(windows),
      seriesOf(windows, OK()),
      NOW,
    );
    expect(recovered.alerts.size).toBe(0);
    const again = foldExhaustionAlerts(
      recovered.alerts,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(again.notices).toHaveLength(1);
  });

  it("never re-arms on unknown — a data gap is not a recovery", () => {
    const windows = [FIVE_H];
    const series = CRITICAL();
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, series),
      NOW,
    );
    // 45 quiet minutes: the SAME journal, only the clock moved — the tail
    // is past the stale belt, so the forecast reads unknown.
    const later = NOW + 45 * MIN;
    const gap = foldExhaustionAlerts(
      fired.alerts,
      accountsOf(windows),
      seriesOf(windows, series),
      later,
    );
    expect(gap.notices).toHaveLength(0);
    expect(gap.alerts.get(keyOf(windows))).toEqual(FIRED_88);
    // Reports resume inside the same burning segment — the alarm holds.
    const resumed = [...series, report({ reportedAt: later, usedPct: 95 })];
    const back = foldExhaustionAlerts(
      gap.alerts,
      accountsOf(windows),
      seriesOf(windows, resumed),
      later,
    );
    expect(back.notices).toHaveLength(0); // still the same instance
  });

  it("re-fires when a NEW instance is already critical", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    // The window reset: the old instance ran out its clock, the reset anchor
    // jumps a full window, and the fresh instance burns hot too. (The
    // journal stays monotonic — new reports land AFTER the old ones, as
    // production guarantees.)
    const resetAt = FIVE_H_RESETS_AT;
    const later = resetAt + 15 * MIN;
    const nextResetsAt = resetAt + 300 * MIN;
    const nextWindow: UsageWindow = { ...FIVE_H, resetsAt: nextResetsAt };
    const nextSeries = [
      ...CRITICAL(),
      report({ reportedAt: resetAt + 5 * MIN, usedPct: 70, resetsAt: nextResetsAt }),
      report({ reportedAt: later, usedPct: 88, resetsAt: nextResetsAt }),
    ];
    const next = foldExhaustionAlerts(
      fired.alerts,
      // Read after the reset, as the series says.
      accountsOf([nextWindow], "claude", later),
      seriesOf([nextWindow], nextSeries),
      later,
    );
    expect(next.notices).toHaveLength(1);
    expect(next.alerts.get(keyOf([nextWindow]))).toEqual({
      resetsAt: nextWindow.resetsAt,
      usedPct: 88,
    });
  });

  it("judges a turnover as of when the provider looked, never by the fold's clock", () => {
    const fired = foldExhaustionAlerts(NONE, accountsOf([FIVE_H]), seriesOf([FIVE_H], CRITICAL()), NOW);
    const resetAt = FIVE_H_RESETS_AT;
    const later = resetAt + 15 * MIN;
    const nextResetsAt = resetAt + 300 * MIN;
    const nextSeries = [
      ...CRITICAL(),
      report({ reportedAt: resetAt + 5 * MIN, usedPct: 70, resetsAt: nextResetsAt }),
      report({ reportedAt: later, usedPct: 88, resetsAt: nextResetsAt }),
    ];
    // Folded a quarter-hour after the reset, whenever the window was read.
    const noticesOf = (readAt: number, window: UsageWindow) =>
      foldExhaustionAlerts(fired.alerts, accountsOf([window], "claude", readAt), seriesOf([window], nextSeries), later).notices;
    // A session's reading 30 s before the reset that moved it on: the old
    // window corrected — no new instance to fire for.
    expect(noticesOf(resetAt - 30_000, { ...FIVE_H, resetsAt: nextResetsAt, readBy: resetAt - 30_000 })).toHaveLength(0);
    // A poll sent 5 s before and answered 2 s after: the next window only if
    // it refilled by the alarm's own drop.
    const crossed = (usedPct: number): UsageWindow => ({ ...FIVE_H, usedPct, resetsAt: nextResetsAt, readBy: resetAt + 2_000 });
    expect(noticesOf(resetAt - 5_000, crossed(70))).toHaveLength(1);
    expect(noticesOf(resetAt - 5_000, crossed(83))).toHaveLength(0);
    expect(noticesOf(resetAt - 5_000, crossed(82))).toHaveLength(1);
  });

  it("takes a reading stamped past its fold's clock as read now, as the journal does", () => {
    const fired = foldExhaustionAlerts(NONE, accountsOf([FIVE_H]), seriesOf([FIVE_H], CRITICAL()), NOW);
    const resetAt = FIVE_H_RESETS_AT;
    const now = resetAt - 10_000;
    // A cache written before the clock moved back: read, it says, 10 s after
    // the reset — and corrected the reset on. As of now, the old window is
    // still on: a correction, not a new instance to fire for.
    const corrected: UsageWindow = { ...FIVE_H, resetsAt: resetAt + 300 * MIN, readBy: resetAt + 10_000 };
    const burning = ramp(1, 88, (NOW - now) / MIN);
    const next = foldExhaustionAlerts(fired.alerts, accountsOf([corrected], "claude", resetAt + 10_000), seriesOf([corrected], burning), now);
    expect(next.notices).toHaveLength(0);
    expect(next.alerts.get(keyOf([corrected]))).toEqual({ resetsAt: corrected.resetsAt, usedPct: 88 });
  });

  it("survives retention pruning the series' head — no drumbeat", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    // Retention ate the two oldest reports; the window itself is
    // unchanged. A journal-slice identity re-fired here on EVERY report.
    const pruned = CRITICAL().slice(2);
    const held = foldExhaustionAlerts(
      fired.alerts,
      accountsOf(windows),
      seriesOf(windows, pruned),
      NOW,
    );
    expect(held.notices).toHaveLength(0);
  });

  it("holds through a sub-refill dip — a correction is not a top-up", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    // A 1.5pp cross-pane correction restarts the journal's SEGMENT (pace
    // math wants that sensitivity) — but it is no new allowance, so the
    // alarm must hold.
    const later = NOW + 8 * MIN;
    const dipped: UsageWindow = { ...FIVE_H, usedPct: 92 };
    const dipSeries = [
      ...CRITICAL(),
      report({ reportedAt: NOW + 2 * MIN, usedPct: 86.5 }),
      report({ reportedAt: NOW + 6 * MIN, usedPct: 90 }),
      report({ reportedAt: later, usedPct: 92 }),
    ];
    const held = foldExhaustionAlerts(
      fired.alerts,
      accountsOf([dipped]),
      seriesOf([dipped], dipSeries),
      later,
    );
    expect(held.notices).toHaveLength(0);
  });

  it("holds through a DEEP dip when the reset instant never moved", () => {
    // The rule the journal already learned and this file used to contradict.
    // A window instance IS its reset instant: if that has not moved, the
    // window did not turn over and a fall is a bad reading — the reporters
    // send whole percents, and a real journal carried a lone `8` between two
    // `19`s. The journal ignores it; the alarm kept its own copy of the rule
    // WITHOUT the guard, so the same outlier re-armed it and the user got a
    // second banner for one instance, with the countdown going UP.
    //
    // Deliberately deeper than REFILL_DROP_PCT — under the old copy this is
    // exactly what fired.
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(fired.notices).toHaveLength(1);

    const later = NOW + 4 * MIN;
    const dipped: UsageWindow = { ...FIVE_H, usedPct: 77 };
    const held = foldExhaustionAlerts(
      fired.alerts,
      accountsOf([dipped]),
      seriesOf([dipped], [...CRITICAL(), report({ reportedAt: later, usedPct: 77 })]),
      later,
    );
    expect(held.notices).toHaveLength(0);
  });

  it("holds through a slow monotone decline — steps re-arm, never accumulation", () => {
    // usedPct drifts down 0.5pp per fold for 12 folds: every step is under
    // both the segment boundary and the refill threshold. A high-water-mark
    // memory re-fired at −5.5pp cumulative; a per-step memory must not.
    const windows = [FIVE_H];
    let state = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(state.notices).toHaveLength(1);
    for (let step = 1; step <= 12; step += 1) {
      const drifted: UsageWindow = { ...FIVE_H, usedPct: 88 - 0.5 * step };
      state = foldExhaustionAlerts(
        state.alerts,
        accountsOf([drifted]),
        seriesOf([drifted], CRITICAL()),
        NOW,
      );
      expect(state.notices).toHaveLength(0);
    }
  });

  it("re-arms after a top-up — a clockless plan window alarms again", () => {
    // kimi's quota has no reset clock: resetsAt stays null forever, so
    // the instance identity must come from the window's own refill signal
    // — a deep single-step usage drop — never from the reset anchor.
    const quota: UsageWindow = {
      usedPct: 90,
      resetsAt: null,
      windowMinutes: null,
      scope: "quota",
    };
    const windows = [quota];
    const burn = [
      report({ windowMinutes: null, resetsAt: null, reportedAt: NOW - 30 * MIN, usedPct: 60 }),
      report({ windowMinutes: null, resetsAt: null, reportedAt: NOW, usedPct: 90 }),
    ];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows, "kimi"),
      seriesOf(windows, burn, "kimi"),
      NOW,
    );
    expect(fired.notices).toHaveLength(1);
    // Top-up: usage drops (a new segment), then the fresh allowance burns
    // hot again — a SECOND alarm is due.
    const later = NOW + 40 * MIN;
    const topped = [
      ...burn,
      report({ windowMinutes: null, resetsAt: null, reportedAt: NOW + 5 * MIN, usedPct: 10 }),
      report({ windowMinutes: null, resetsAt: null, reportedAt: later - 5 * MIN, usedPct: 40 }),
    ];
    const refreshed: UsageWindow = { ...quota, usedPct: 40 };
    const again = foldExhaustionAlerts(
      fired.alerts,
      accountsOf([refreshed], "kimi"),
      seriesOf([refreshed], topped, "kimi"),
      later,
    );
    expect(again.notices).toHaveLength(1);
  });

  it("holds through sub-jitter reset drift — the journal calls it one instance", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(fired.notices).toHaveLength(1);
    // The provider re-reports the same window with resetsAt drifted +30s
    // — inside INSTANCE_JUMP_MS, the one shared jitter belt, so the SAME
    // instance.
    const drifted: UsageWindow = {
      ...FIVE_H,
      resetsAt: FIVE_H_RESETS_AT + 30_000,
    };
    const later = NOW + MIN;
    const series = [
      ...CRITICAL(),
      report({ reportedAt: later, usedPct: 89, resetsAt: drifted.resetsAt }),
    ];
    const held = foldExhaustionAlerts(
      fired.alerts,
      accountsOf([drifted]),
      seriesOf([drifted], series),
      later,
    );
    expect(held.notices).toHaveLength(0);
  });

  it("holds when a live window's reset jumps forward — only expiry re-arms", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(fired.notices).toHaveLength(1);
    // Far past the jitter belt, but the fired instance's reset has not come
    // yet: a live window cannot move its own end, so this is not a turnover
    // (codex's not-yet-started windows re-mint their reset on every poll).
    // The rows after the jump burn hot on their own, so a wrongly cut
    // segment would re-fire rather than merely go unknown.
    const moved: UsageWindow = { ...FIVE_H, resetsAt: FIVE_H_RESETS_AT + 90 * MIN };
    const later = NOW + 6 * MIN;
    const held = foldExhaustionAlerts(
      fired.alerts,
      accountsOf([moved]),
      seriesOf([moved], [
        ...CRITICAL(),
        report({ reportedAt: NOW + MIN, usedPct: 89, resetsAt: moved.resetsAt }),
        report({ reportedAt: later, usedPct: 94, resetsAt: moved.resetsAt }),
      ]),
      later,
    );
    expect(held.notices).toHaveLength(0);
  });

  it("alarms one window of an account without touching its siblings", () => {
    // The commonest production shape: one account, several windows, only
    // one on pace to run out.
    const week: UsageWindow = {
      usedPct: 30,
      resetsAt: NOW + 6 * 24 * 60 * MIN,
      windowMinutes: 10_080,
    };
    const windows = [FIVE_H, week];
    const { alerts, notices } = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(notices).toHaveLength(1);
    expect(notices[0].key).toBe(keyOf(windows));
    expect(alerts.size).toBe(1);
    expect(alerts.get(keyOf(windows))).toEqual(FIRED_88);
  });

  it("drops the memory when the account stops reporting — and re-alarms on return", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    const gone = foldExhaustionAlerts(
      fired.alerts,
      new Map<string, AccountUsage>([
        ["claude", { kind: "unavailable", reason: "api-key", reportedAt: NOW }],
      ]),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(gone.notices).toHaveLength(0);
    expect(gone.alerts.size).toBe(0);
    const returned = foldExhaustionAlerts(
      gone.alerts,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(returned.notices).toHaveLength(1); // still-critical earns a fresh alarm
  });

  it("holds through expiry — a passed reset is a data gap, not a recovery", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    // The reset instant passes with no fresh report: the forecast hides
    // behind expiry (unknown); the alarm keeps its instance memory.
    const later = FIVE_H_RESETS_AT + MIN;
    const expired = foldExhaustionAlerts(
      fired.alerts,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      later,
    );
    expect(expired.notices).toHaveLength(0);
    expect(expired.alerts.get(keyOf(windows))).toEqual(FIRED_88);
  });

  it("drops a vanished window's memory while the account keeps reporting", () => {
    const windows = [FIVE_H];
    const fired = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    const week: UsageWindow = {
      usedPct: 30,
      resetsAt: NOW + 6 * 24 * 60 * MIN,
      windowMinutes: 10_080,
    };
    const without = foldExhaustionAlerts(
      fired.alerts,
      accountsOf([week]),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(without.alerts.size).toBe(0);
  });

  it("ignores accounts that never reported and windows without series", () => {
    const { alerts, notices } = foldExhaustionAlerts(
      NONE,
      new Map<string, AccountUsage>([
        ["opencode", { kind: "unavailable", reason: "api-key", reportedAt: NOW }],
        [
          "claude",
          {
            kind: "reported",
            windows: [FIVE_H],
            reportedAt: NOW - MIN,
            sourcePaneId: "p",
          },
        ],
      ]),
      new Map(),
      NOW,
    );
    expect(notices).toHaveLength(0);
    expect(alerts.size).toBe(0);
  });

  it("alarms per window, agents isolated", () => {
    const claudeWindows = [FIVE_H];
    const codexWindows: UsageWindow[] = [
      { usedPct: 88, resetsAt: NOW + 155 * MIN, windowMinutes: 300 },
    ];
    const accounts = new Map<string, AccountUsage>([
      ...accountsOf(claudeWindows),
      ...accountsOf(codexWindows, "codex"),
    ]);
    const byKey = new Map([
      ...seriesOf(claudeWindows, CRITICAL()),
      ...seriesOf(codexWindows, OK().map((r) => ({ ...r, agent: "codex" })), "codex"),
    ]);
    const { notices } = foldExhaustionAlerts(NONE, accounts, byKey, NOW);
    expect(notices).toHaveLength(1);
    expect(notices[0].key).toBe(keyOf(claudeWindows));
  });

  it("phrases the notice from the popover's own captions", () => {
    const windows = [FIVE_H];
    const { notices } = foldExhaustionAlerts(
      NONE,
      accountsOf(windows),
      seriesOf(windows, CRITICAL()),
      NOW,
    );
    expect(notices[0].title).toBe("claude 5h window hits the limit in ~12m");
    expect(notices[0].body).toBe("resets in 2h 35m");
  });

  it("covers scoped plan windows with no reset clock", () => {
    const quota: UsageWindow = {
      usedPct: 90,
      resetsAt: null,
      windowMinutes: null,
      scope: "quota",
    };
    const windows = [quota];
    const series = [
      report({
        agent: "kimi",
        windowMinutes: null,
        resetsAt: null,
        reportedAt: NOW - 30 * MIN,
        usedPct: 60,
      }),
      report({
        agent: "kimi",
        windowMinutes: null,
        resetsAt: null,
        reportedAt: NOW,
        usedPct: 90,
      }),
    ];
    const { notices } = foldExhaustionAlerts(
      NONE,
      accountsOf(windows, "kimi"),
      seriesOf(windows, series, "kimi"),
      NOW,
    );
    expect(notices).toHaveLength(1);
    expect(notices[0].title).toBe("kimi quota window hits the limit in ~10m");
    expect(notices[0].body).toBe("plan allowance");
  });
});
