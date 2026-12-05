import { describe, expect, it } from "vitest";
import { formatPct } from "./format";
import {
  accountWindowKeys,
  currentSegment,
  decodeWindowReport,
  encodeWindowReport,
  instanceChanged,
  placeableWindows,
  pruneReports,
  shouldRecord,
  SEGMENT_DROP_PCT,
  SIGNIFICANT_PCT,
  storedReportKey,
  windowInstances,
  windowReportKey,
  type WindowReport,
} from "./reportJournal";
import {
  accountWindowForecasts,
  panelWindowLines,
  windowForecast,
  windowVerdict,
  type WindowForecast,
} from "./windowForecast";
import { NO_REPORTS } from "./reportJournal";
import type { AccountUsage, UsageWindow } from "./usage";

import { TEST_NOW, windowReport as report } from "./reportJournal.testSupport";
import { present } from "@keepdeck/plugin-api/testing";

const NOW = TEST_NOW;
const MIN = 60_000;

/** A steady ramp: `pctPerMin` growth, newest report at `now`. */
const ramp = (
  pctPerMin: number,
  points: number,
  stepMin: number,
  lastPct: number,
  resetsAt: number | null = NOW + 155 * MIN,
): WindowReport[] =>
  Array.from({ length: points }, (_, index) => {
    const minutesAgo = (points - 1 - index) * stepMin;
    return report({
      reportedAt: NOW - minutesAgo * MIN,
      usedPct: lastPct - pctPerMin * minutesAgo,
      resetsAt,
    });
  });

const FIVE_H: UsageWindow = {
  usedPct: 62,
  resetsAt: NOW + 155 * MIN,
  windowMinutes: 300,
};

describe("reportJournal", () => {
  it("keys a window by agent, length and scope", () => {
    expect(windowReportKey("claude", { windowMinutes: 300 })).toBe(
      "claude\x00300\x00",
    );
    expect(
      windowReportKey("codex", { windowMinutes: null, scope: "quota" }),
    ).toBe("codex\x00?\x00quota");
  });

  it("records changes and heartbeats, drops chatter and replays", () => {
    const last = report();
    expect(shouldRecord(undefined, last)).toBe(true);
    expect(
      shouldRecord(last, report({ reportedAt: last.reportedAt + 2_000 })),
    ).toBe(false); // same pct, same reset, 2s later — chatter
    expect(
      shouldRecord(
        last,
        report({ reportedAt: last.reportedAt + 2_000, usedPct: 10.5 }),
      ),
    ).toBe(true);
    expect(
      shouldRecord(last, report({ reportedAt: last.reportedAt - 1 })),
    ).toBe(false); // replay never rewrites history
    expect(
      shouldRecord(last, report({ reportedAt: last.reportedAt + 6 * MIN })),
    ).toBe(true); // heartbeat keeps "pace ~0" a fresh fact
  });

  it("segments where the RESET moved, not merely where usage fell", () => {
    // A window instance IS its reset instant. A real turnover moves both.
    const reset = [
      report({ reportedAt: NOW - 60 * MIN, usedPct: 90, resetsAt: NOW - 40 * MIN }),
      report({ reportedAt: NOW - 30 * MIN, usedPct: 3, resetsAt: NOW + 260 * MIN }),
      report({ reportedAt: NOW - 20 * MIN, usedPct: 5, resetsAt: NOW + 260 * MIN }),
    ];
    expect(currentSegment(reset, {})).toHaveLength(2);
    expect(currentSegment(reset, {})[0].usedPct).toBe(3);

    // A forward reset jump alone is still a boundary — the counter need not
    // have fallen for the window to have turned over.
    const jumped = [
      report({ reportedAt: NOW - 60 * MIN, resetsAt: NOW - 40 * MIN }),
      report({ reportedAt: NOW - 30 * MIN, resetsAt: NOW + 260 * MIN, usedPct: 11 }),
    ];
    expect(currentSegment(jumped, {})).toHaveLength(1);
  });

  it("keeps a lone bad reading from passing as a window turnover", () => {
    // THE inversion, from a real journal: the reporters send whole percents,
    // and one spurious low reading landed between two honest ones with the
    // reset instant UNCHANGED. Restarting the segment there made the climb
    // back to the true level read as burn — 1.42 %/min against an actual
    // 0.16 — and a window with 3h40m of headroom was announced as running
    // out in forty minutes.
    const spike = [
      report({ reportedAt: NOW - 44 * MIN, usedPct: 13 }),
      report({ reportedAt: NOW - 20 * MIN, usedPct: 17 }),
      report({ reportedAt: NOW - 6 * MIN, usedPct: 19 }),
      report({ reportedAt: NOW - 5 * MIN, usedPct: 8 }), // the outlier
      report({ reportedAt: NOW, usedPct: 19 }),
    ];
    expect(currentSegment(spike, {})).toHaveLength(5);

    // The whole point: the verdict flips with it. Reset is 155m out, and
    // the honest pace over this tail lands nowhere near the ceiling.
    const forecast = windowForecast(spike, FIVE_H, NOW);
    expect(forecast.kind).toBe("lasts");
  });

  it("still segments on a drop when the window has no known reset", () => {
    // Plan windows report no reset instant, so the fall is the only
    // evidence a turnover happened and has to keep counting as one.
    const dropped = [
      report({ reportedAt: NOW - 60 * MIN, usedPct: 90, resetsAt: null }),
      report({ reportedAt: NOW - 30 * MIN, usedPct: 3, resetsAt: null }),
      report({ reportedAt: NOW - 20 * MIN, usedPct: 5, resetsAt: null }),
    ];
    expect(currentSegment(dropped, {})).toHaveLength(2);
    expect(currentSegment(dropped, {})[0].usedPct).toBe(3);
  });

  it("cuts a dormant codex week once, not at every re-minted reset", () => {
    // Real codex shape (10-01): the week expired, nothing used it yet, and
    // every poll answered 0% ending one week after the request — the reset
    // walked forward 103s, then 6s. The anchor froze at first use.
    const WEEK = 7 * 24 * 60 * MIN;
    const firstUse = NOW - 60 * MIN;
    const journal = [
      report({ reportedAt: NOW - 5000 * MIN, usedPct: 29, resetsAt: NOW - 4000 * MIN }),
      report({ reportedAt: firstUse - 163_000, usedPct: 0, resetsAt: firstUse - 163_000 + WEEK }),
      report({ reportedAt: firstUse - 60_000, usedPct: 0, resetsAt: firstUse - 60_000 + WEEK }),
      report({ reportedAt: firstUse - 54_000, usedPct: 0, resetsAt: firstUse - 54_000 + WEEK }),
      report({ reportedAt: firstUse, usedPct: 0, resetsAt: firstUse + WEEK }),
      report({ reportedAt: firstUse + 5 * MIN, usedPct: 1, resetsAt: firstUse + WEEK + 2_000 }),
      report({ reportedAt: firstUse + 30 * MIN, usedPct: 4, resetsAt: firstUse + WEEK + 1_000 }),
    ];
    // One boundary (the real expiry), and the trajectory starts at the first
    // spend — the four dormant zeros carry no pace.
    expect(currentSegment(journal, {}).map((row) => row.usedPct)).toEqual([1, 4]);
  });

  it("turns a window over at its reset, or before it when the next window's end arrives early", () => {
    const old = report({ reportedAt: NOW - 10 * MIN, usedPct: 40, resetsAt: NOW });
    const at = (reportedAt: number, resetsAt: number) => report({ reportedAt, usedPct: 2, resetsAt });
    // Arriving exactly at the old reset carrying a new one IS a turnover.
    expect(currentSegment([old, at(NOW, NOW + 300 * MIN)], {})).toHaveLength(1);
    // A second before it, stamped when the poll was sent: the answer is the
    // next window's, ending a whole window on — a turnover too.
    expect(currentSegment([old, at(NOW - 1_000, NOW - 1_000 + 300 * MIN)], {})).toHaveLength(1);
    // However long the window went unread before it: three quiet hours,
    // then a poll sent a second before the reset.
    const lastSeen = report({ reportedAt: NOW - 180 * MIN, usedPct: 70, resetsAt: NOW });
    expect(currentSegment([lastSeen, at(NOW - 1_000, NOW + 300 * MIN)], {})).toHaveLength(1);
    // Read five minutes before its end, a window whose end moved is a live
    // one corrected, not a new one — however far the end moved.
    expect(currentSegment([old, at(NOW - 5 * MIN, NOW + 180 * MIN)], {})).toHaveLength(2);
    // A window waiting for first use, polled four hours apart: its end
    // walked exactly as far as the clock did — no leap, no turnover.
    const idle = (reportedAt: number) => report({ reportedAt, usedPct: 0, resetsAt: reportedAt + 300 * MIN });
    expect(currentSegment([idle(NOW - 240 * MIN), idle(NOW)], {})).toHaveLength(2);
  });

  it("cuts a week at a reply that crossed its reset, with no start stated", () => {
    // A rolling week states no start: the cut alone keeps its readings apart.
    const reset = NOW - 30 * MIN;
    const WEEK = 7 * 24 * 60 * MIN;
    const journal = [
      report({ windowMinutes: 10_080, reportedAt: reset - 60 * MIN, usedPct: 70, resetsAt: reset }),
      report({ windowMinutes: 10_080, reportedAt: reset - 1_000, usedPct: 0, resetsAt: reset + WEEK }),
      report({ windowMinutes: 10_080, reportedAt: reset + 10 * MIN, usedPct: 1, resetsAt: reset + WEEK }),
      report({ windowMinutes: 10_080, reportedAt: reset + 20 * MIN, usedPct: 2, resetsAt: reset + WEEK }),
    ];
    expect(currentSegment(journal, {}).map((row) => row.usedPct)).toEqual([1, 2]);
  });

  it("starts the trajectory at the first spend, and keeps an idle one whole", () => {
    const rows = (pcts: number[]) =>
      pcts.map((usedPct, index) =>
        report({ reportedAt: NOW - (pcts.length - index) * 5 * MIN, usedPct }),
      );
    const pcts = (segment: WindowReport[]) => segment.map((row) => row.usedPct);
    expect(pcts(currentSegment(rows([0, 0, 0, 1, 2]), {}))).toEqual([1, 2]);
    // Residue under the journal's significance is not spend.
    expect(pcts(currentSegment(rows([0, 0.05, 1, 0, 2]), {}))).toEqual([1, 0, 2]);
    // No spend at all: the idle answer needs the whole span.
    expect(currentSegment(rows([0, 0, 0]), {})).toHaveLength(3);
  });

  it("paces a calendar month by its own length, not its nominal thirty days", () => {
    // February: 28 days, so 1% of it is 6h43m of evidence — 6h50m is
    // enough, where a nominal month would want 7h12m.
    const month: UsageWindow = { usedPct: 20, resetsAt: NOW + 18 * 24 * 60 * MIN, startsAt: NOW - 10 * 24 * 60 * MIN, windowMinutes: 43_200 };
    const steady = ramp(0.002, 42, 10, 20, month.resetsAt).map((row) => ({ ...row, windowMinutes: 43_200 }));
    expect(windowForecast(steady, month, NOW).kind).toBe("lasts");
    // The same readings in a 31-day month are not yet evidence: 1% is 7h26m.
    const long: UsageWindow = { ...month, startsAt: NOW - 13 * 24 * 60 * MIN };
    expect(windowForecast(steady, long, NOW).kind).toBe("unknown");
  });

  it("keeps a window that states its start to its own readings, though the reset was not cut", () => {
    // December polled every five minutes, then a poll sent at Dec 31,
    // 23:59:59 answered with January's 0% and its Feb 1 reset — stamped
    // while December's reset was still ahead, so the journal saw no
    // turnover and filed the month's tail with January.
    const at = (iso: string) => Date.parse(iso);
    const december = Array.from({ length: 650 }, (_, index) =>
      report({ agent: "codex", windowMinutes: 43_200, usedPct: 1, reportedAt: at("2026-12-31T23:55:00Z") - (649 - index) * 5 * MIN, resetsAt: at("2027-01-01T00:00:00Z") }),
    );
    const january = (iso: string, usedPct: number) =>
      report({ agent: "codex", windowMinutes: 43_200, usedPct, reportedAt: at(iso), resetsAt: at("2027-02-01T00:00:00Z") });
    const journal = [
      ...december,
      january("2026-12-31T23:59:59Z", 0),
      january("2027-01-01T00:00:00Z", 2), // read at the start: the window's own
      january("2027-01-01T00:20:00Z", 4),
    ];
    const month: UsageWindow = { usedPct: 4, resetsAt: at("2027-02-01T00:00:00Z"), startsAt: at("2027-01-01T00:00:00Z"), windowMinutes: 43_200 };
    expect(currentSegment(journal, month).map((row) => row.usedPct)).toEqual([2, 4]);
    // Twenty minutes are no evidence for a month: no verdict, where December's
    // flat tail had read as "lasts", ~8% used at the reset.
    expect(windowForecast(journal, month, at("2027-01-01T00:30:00Z")).kind).toBe("unknown");
  });

  it("scales the retention horizon with the window length", () => {
    // Observed through pruneReports: a 5h window keeps ~7.5h (1.5 windows),
    // a plan window keeps a week.
    const at449 = report({ reportedAt: NOW - 449 * MIN });
    const at451 = report({ reportedAt: NOW - 451 * MIN });
    expect(pruneReports([at451, at449], NOW)).toEqual([at449]);
    const plan6d = report({ windowMinutes: null, reportedAt: NOW - 6 * 24 * 60 * MIN });
    const plan8d = report({ windowMinutes: null, reportedAt: NOW - 8 * 24 * 60 * MIN });
    expect(pruneReports([plan8d, plan6d], NOW)).toEqual([plan6d]);
  });

  it("keeps a month polled around the clock whole, and still caps a chattering reporter", () => {
    // A steady month: a heartbeat every five minutes for the whole 45-day
    // retention, and a thousand usage steps between them — all of it kept.
    const month = (reportedAt: number) => report({ windowMinutes: 43_200, reportedAt });
    const heartbeats = Array.from({ length: 12_960 }, (_, index) => month(NOW - (12_959 - index) * 5 * MIN));
    const steps = Array.from({ length: 1_000 }, (_, index) => month(NOW - (999 - index) * 5 * MIN - 2.5 * MIN));
    const steady = [...heartbeats, ...steps].sort((a, b) => a.reportedAt - b.reportedAt);
    expect(pruneReports(steady, NOW)).toHaveLength(13_960);
    // A reporter writing every second: the newest 7.5h of heartbeats' worth
    // plus the headroom survive (90 + 4000), the rest is chatter.
    const chatter = Array.from({ length: 5_000 }, (_, index) => report({ reportedAt: NOW - (4_999 - index) * 1_000 }));
    const capped = pruneReports(chatter, NOW);
    expect(capped).toHaveLength(4_090);
    expect(capped[capped.length - 1]).toBe(chatter[chatter.length - 1]);
  });

  it("floors short-window retention at 6h — through pruneReports", () => {
    const at5h = report({ windowMinutes: 60, reportedAt: NOW - 300 * MIN });
    const at7h = report({ windowMinutes: 60, reportedAt: NOW - 420 * MIN });
    expect(pruneReports([at7h, at5h], NOW)).toEqual([at5h]);
  });

  it("heals future-stamped records out — they would block every later write", () => {
    const future = report({ reportedAt: NOW + 24 * 60 * MIN });
    const fresh = report({ reportedAt: NOW - 10 * MIN });
    expect(pruneReports([fresh, future], NOW)).toEqual([fresh]);
  });

  it("mints distinct keys for duplicated tuples and round-trips the ordinal", () => {
    const a = { usedPct: 30, resetsAt: NOW + 100 * MIN, windowMinutes: null };
    const b = { usedPct: 88, resetsAt: NOW + 900 * MIN, windowMinutes: null };
    const keys = accountWindowKeys("codex", [a, b]);
    const keyA = present(keys.get(a), "the first window's key");
    const keyB = present(keys.get(b), "the second window's key");
    expect(keyA.key).not.toBe(keyB.key);
    expect(keyA.ordinal).toBe(0);
    expect(keyB.ordinal).toBe(1);
    // Ordinals are ALWAYS minted, so a tuple's duplicate count changing
    // between reports cannot re-key (and reset) the surviving window.
    const lone = { usedPct: 10, resetsAt: NOW + 100 * MIN, windowMinutes: 300 };
    expect(accountWindowKeys("claude", [lone]).get(lone)).toEqual({
      key: `${windowReportKey("claude", lone)}\x000`,
      ordinal: 0,
    });
    // A stored record regroups under the SAME key after a reload.
    const stored = report({ agent: "codex", windowMinutes: null, ordinal: 1 });
    expect(storedReportKey(stored)).toBe(keyB.key);
    expect(decodeWindowReport(encodeWindowReport(stored))).toEqual(stored);
  });

  it("keys a window naming its meter by it, wherever it stands among its likes", () => {
    // The finding: codex's duration-less pair, and a whole report without
    // the first. By order, the secondary took the primary's key — and its
    // history. By meter, each keeps its own.
    const primary = { usedPct: 30, resetsAt: NOW + 100 * MIN, windowMinutes: null, meter: "codex/primary" };
    const secondary = { usedPct: 88, resetsAt: NOW + 900 * MIN, windowMinutes: null, meter: "codex/secondary" };
    const both = accountWindowKeys("codex", [primary, secondary]);
    const alone = { ...secondary, usedPct: 89 };
    expect(accountWindowKeys("codex", [alone]).get(alone)).toEqual(both.get(secondary));
    expect(both.get(primary)?.key).not.toBe(both.get(secondary)?.key);
    expect(both.get(secondary)).toEqual({ key: `${windowReportKey("codex", secondary)}\x00=codex/secondary`, meter: "codex/secondary" });
    // Its length and scope stay in its key: a meter whose length moved is
    // paced as another series, never one 5h and week mixed.
    const weekly = { ...primary, windowMinutes: 10_080 };
    expect(accountWindowKeys("codex", [weekly]).get(weekly)?.key).not.toBe(both.get(primary)?.key);
    // A record regroups under the key it was written to; one written before
    // meters, by its order as then.
    const stored = report({ agent: "codex", windowMinutes: null, meter: "codex/secondary" });
    expect(storedReportKey(stored)).toBe(both.get(secondary)?.key);
    expect(decodeWindowReport(encodeWindowReport(stored))).toEqual(stored);
    const anonymous = { usedPct: 30, resetsAt: null, windowMinutes: null };
    expect(storedReportKey(report({ agent: "codex", windowMinutes: null }))).toBe(accountWindowKeys("codex", [anonymous]).get(anonymous)?.key);
  });

  it("reads back no record whose meter it cannot place", () => {
    const line = (meter: unknown) => JSON.stringify({ ...report(), meter });
    expect(decodeWindowReport(line("codex/primary"))?.meter).toBe("codex/primary");
    for (const meter of ["", "a\0b", 42, null]) expect(decodeWindowReport(line(meter))).toBeNull();
  });

  it("places no window whose meter cannot be told: unusable, or named twice", () => {
    // What reaches the host at run time, whatever a plugin's types said.
    const window = (meter?: unknown) => ({ usedPct: 10, resetsAt: null, windowMinutes: 300, ...(meter === undefined ? {} : { meter }) });
    const kept = [window(), window("a"), window("b")];
    expect(placeableWindows(kept)).toBeNull();
    const twice = [window("a"), window("a"), window("b"), window()];
    expect(placeableWindows(twice)).toEqual([window("b"), window()]);
    for (const meter of ["", "x\0y", 42]) expect(placeableWindows([window(meter), window("b")])).toEqual([window("b")]);
  });

  it("clamps stored usedPct into 0..100 like the cache codec", () => {
    const wild = report({ usedPct: 1e9 });
    expect(present(decodeWindowReport(encodeWindowReport(wild)), "the decoded wild report").usedPct).toBe(100);
    const negative = report({ usedPct: -5 });
    expect(present(decodeWindowReport(encodeWindowReport(negative)), "the decoded negative report").usedPct).toBe(0);
  });

  it("reads back how late a record can have been read, and none from a record written before", () => {
    const measured = report({ flightMs: 7_000 });
    expect(decodeWindowReport(encodeWindowReport(measured))).toEqual(measured);
    expect(decodeWindowReport(encodeWindowReport(report({ flightMs: 0 })))?.flightMs).toBe(0);
    // Written before it was measured, or not a flight at all: the record
    // stands, its timing unknown.
    expect(decodeWindowReport(encodeWindowReport(report()))).not.toHaveProperty("flightMs");
    for (const flightMs of [-1, "7000", null, Number.NaN]) {
      expect(decodeWindowReport(JSON.stringify({ ...report(), flightMs }))).toEqual(report());
    }
  });

  it("round-trips the codec and rejects junk", () => {
    const item = report({ scope: "quota" });
    expect(decodeWindowReport(encodeWindowReport(item))).toEqual(item);
    expect(decodeWindowReport("torn{")).toBeNull();
    expect(decodeWindowReport(JSON.stringify({ agent: "", usedPct: 1, reportedAt: 1 }))).toBeNull();
    expect(
      decodeWindowReport(JSON.stringify({ agent: "a", usedPct: 1, reportedAt: 0 })),
    ).toBeNull();
  });

  it("prune drops the aged and keeps the recent", () => {
    const old = report({ reportedAt: NOW - 100 * 60 * MIN });
    const fresh = report({ reportedAt: NOW - 10 * MIN });
    expect(pruneReports([old, fresh], NOW)).toEqual([fresh]);
  });
});

describe("windowForecast", () => {
  it("reads the pace from the first spend, not from a dormant window's zeros", () => {
    // An open app polls a codex week that waits for first use: a zero every
    // heartbeat for hours, then the spend starts inside the lookback. The
    // zeros used to stay in the tail and dilute the pace ~9× — a week
    // running out in two days read as "lasts".
    const resetsAt = NOW + 3 * 24 * 60 * MIN;
    const week: UsageWindow = { usedPct: 8, resetsAt, windowMinutes: 10_080 };
    const at = (minutesAgo: number, usedPct: number) =>
      report({ reportedAt: NOW - minutesAgo * MIN, usedPct, resetsAt });
    const spend = Array.from({ length: 29 }, (_, index) => {
      const minutesAgo = 140 - index * 5;
      return at(minutesAgo, 1 + 0.05 * (140 - minutesAgo));
    });
    const zeros = Array.from({ length: 96 }, (_, index) => at(620 - index * 5, 0));
    const verdict = windowForecast([...zeros, ...spend], week, NOW);
    expect(verdict).toMatchObject({ kind: "out" });
    expect(verdict).toEqual(windowForecast(spend, week, NOW));
  });

  it("anchors the lookback to the newest report, not the ticking clock", () => {
    // A burst 44m ago inside a 45m lookback: one clock tick later the tick
    // itself must NOT change the verdict — only new reports may.
    const burst = [
      report({ reportedAt: NOW - 46 * MIN, usedPct: 10 }),
      report({ reportedAt: NOW - 44 * MIN, usedPct: 30 }),
      report({ reportedAt: NOW - 30 * MIN, usedPct: 30.2 }),
      report({ reportedAt: NOW - 4 * MIN, usedPct: 30.4 }),
    ];
    const before = windowForecast(burst, FIVE_H, NOW);
    const after = windowForecast(burst, FIVE_H, NOW + 2 * MIN);
    expect(after.kind).toBe(before.kind);
  });

  it("ignores reports older than the lookback behind the newest one", () => {
    // A 5h window's lookback is 45m behind the NEWEST report: an ancient
    // steep point must not drive today's pace.
    const tail = [
      report({ reportedAt: NOW - 50 * MIN, usedPct: 5 }),
      report({ reportedAt: NOW - 40 * MIN, usedPct: 62 }),
      report({ reportedAt: NOW - 20 * MIN, usedPct: 62 }),
      report({ reportedAt: NOW, usedPct: 62 }),
    ];
    // Inside the lookback the usage is flat → idle, EXACTLY: the fit is
    // taken from the newest report, so a flat tail has a covariance of zero
    // rather than a few-ulp residue that would read as a pace.
    expect(windowForecast(tail, FIVE_H, NOW)).toEqual({ kind: "idle" });
  });

  it("weighs recent readings heavier, so a hard turn still raises the alarm", () => {
    // The fit exists to survive ±1 quantisation noise, but an UNWEIGHTED one
    // is order-blind — and pace is not. These two tails are opposites: nine
    // flat readings then a jump (someone just started; the wall is minutes
    // away) versus a jump then nine flat (someone spent and went to read;
    // the wall is never). A plain least-squares slope returns the SAME
    // answer for both, which pushed the run-out past the critical hour and
    // silenced the exhaustion alarm on the dangerous one.
    const tail = (pcts: number[]) =>
      pcts.map((usedPct, index) =>
        report({
          reportedAt: NOW - (pcts.length - 1 - index) * 5 * MIN,
          usedPct,
          resetsAt: NOW + 300 * MIN,
        }),
      );
    const window: UsageWindow = {
      usedPct: 70,
      resetsAt: NOW + 300 * MIN,
      windowMinutes: 300,
    };
    const turn = windowForecast(tail([40, 40, 40, 40, 40, 40, 40, 40, 40, 70]), window, NOW);
    const idled = windowForecast(tail([40, 70, 70, 70, 70, 70, 70, 70, 70, 70]), window, NOW);
    expect(turn).toMatchObject({ kind: "out", level: "critical" });
    expect(idled).toMatchObject({ kind: "out", level: "warn" });
    // Not merely different levels — the run-outs are far apart, which is the
    // property an unweighted fit cannot have.
    if (turn.kind === "out" && idled.kind === "out") {
      expect(idled.outAt - turn.outAt).toBeGreaterThan(90 * MIN);
    }
  });

  it("still averages quantisation noise away on a steady climb", () => {
    // The other half of the same trade: whole-percent reporting means every
    // reading carries up to a point of noise, and the endpoint line put all
    // of it on the slope. A true 0.16 %/min climb read as 0.114 that way.
    const points = Array.from({ length: 21 }, (_, index) => {
      const minutesAgo = (20 - index) * 2.2;
      const exact = 13 + 0.16 * (20 - minutesAgo / 2.2) * 2.2;
      const noise = index === 0 ? 1 : index === 20 ? -1 : 0;
      return report({
        reportedAt: NOW - minutesAgo * MIN,
        usedPct: Math.round(exact) + noise,
        resetsAt: NOW + 600 * MIN,
      });
    });
    const window: UsageWindow = {
      usedPct: points[points.length - 1].usedPct,
      resetsAt: NOW + 600 * MIN,
      windowMinutes: 300,
    };
    const verdict = windowForecast(points, window, NOW);
    expect(verdict.kind).toBe("out");
    if (verdict.kind === "out") {
      // Recovered pace, read back off the projection. The endpoint line
      // would have said 0.114 here — a 29% understatement that puts the
      // run-out three hours further away than it is.
      const paceMin = (100 - window.usedPct) / ((verdict.outAt - NOW) / MIN);
      expect(paceMin).toBeGreaterThan(0.135);
      expect(paceMin).toBeLessThan(0.175);
    }
  });

  it("keeps a fresh-tail verdict through a silent stretch — push data does not age", () => {
    // claude stamps reports by transcript mtime; a 10-minute tool call is
    // silence, not idleness. A verdict computed from a fresh tail must
    // survive it (only the already-at-the-wall escalation needs freshness).
    const verdict = windowForecast(ramp(0.29, 5, 10, 62), FIVE_H, NOW + 10 * MIN);
    expect(verdict.kind).toBe("out");
  });

  it("never escalates to critical during silence — amber holds, red needs data", () => {
    // Pace says out in ~20m, but the stream has been quiet 20m: the
    // verdict stays (push data does not age) at WARN — a red countdown on
    // an idle window was the original false-alarm finding.
    const quiet = [
      report({ reportedAt: NOW - 40 * MIN, usedPct: 70 }),
      report({ reportedAt: NOW - 20 * MIN, usedPct: 80 }),
    ];
    const verdict = windowForecast(quiet, FIVE_H, NOW);
    expect(verdict).toMatchObject({ kind: "out", level: "warn" });
  });

  it("goes unknown when the report stream stops — no red alarm on an idle account", () => {
    // Steep pace, but the newest report is 20 minutes old: extrapolating a
    // dead stream painted 'runs out in ~0m' over an idle window.
    const idle = [
      report({ reportedAt: NOW - 40 * MIN, usedPct: 70 }),
      report({ reportedAt: NOW - 20 * MIN, usedPct: 90 }),
    ];
    expect(windowForecast(idle, FIVE_H, NOW).kind).toBe("unknown");
  });

  it("refuses to extrapolate a long window from a short burst", () => {
    // A week-long window with 10 minutes of reports: honest answer is
    // "don't know yet", not "runs out ~6d early".
    const week: UsageWindow = {
      usedPct: 30,
      resetsAt: NOW + 6 * 24 * 60 * MIN,
      windowMinutes: 10_080,
    };
    const burst = [
      report({ windowMinutes: 10_080, reportedAt: NOW - 10 * MIN, usedPct: 2, resetsAt: week.resetsAt }),
      report({ windowMinutes: 10_080, reportedAt: NOW, usedPct: 30, resetsAt: week.resetsAt }),
    ];
    expect(windowForecast(burst, week, NOW).kind).toBe("unknown");
  });

  it("is unknown without enough recent evidence", () => {
    expect(windowForecast([], FIVE_H, NOW).kind).toBe("unknown");
    expect(windowForecast([report()], FIVE_H, NOW).kind).toBe("unknown");
    // Two points 2 minutes apart — span too short to call a pace.
    expect(
      windowForecast(
        [
          report({ reportedAt: NOW - 2 * MIN, usedPct: 10 }),
          report({ reportedAt: NOW, usedPct: 11 }),
        ],
        FIVE_H,
        NOW,
      ).kind,
    ).toBe("unknown");
  });

  it("says the window lasts when the pace survives to the reset", () => {
    // 0.1%/min: 38% left needs 380m, reset in 155m → survives.
    const slow = windowForecast(ramp(0.1, 5, 10, 62), FIVE_H, NOW);
    expect(slow.kind).toBe("lasts");
    // Flat usage → a real answer, and its own kind: nothing is being spent.
    const flat = windowForecast(ramp(0, 5, 10, 62), FIVE_H, NOW);
    expect(flat).toEqual({ kind: "idle" });
  });

  it("refuses to project from a journal that contradicts itself", () => {
    // A FALLING counter is not "idle" — it is impossible, so this tail
    // straddles something segmentation could not see (a provider that reset
    // but lagged its `resetsAt`). Calling it "not spending" stated a
    // confident falsehood over a window that may be climbing hard, for a
    // whole lookback horizon.
    const falling = [
      report({ reportedAt: NOW - 40 * MIN, usedPct: 88 }),
      report({ reportedAt: NOW - 30 * MIN, usedPct: 90 }),
      report({ reportedAt: NOW - 20 * MIN, usedPct: 1 }),
      report({ reportedAt: NOW - 10 * MIN, usedPct: 3 }),
      report({ reportedAt: NOW, usedPct: 4 }),
    ];
    const contradicted = windowForecast(falling, FIVE_H, NOW);
    expect(contradicted).toEqual({ kind: "unknown", contradictory: true });
    // Reports enough, that do not add up — never "too few" of them.
    expect(windowVerdict(FIVE_H, contradicted, NOW)?.text).toBe("No forecast — the recent reports don't add up");
    expect(windowVerdict(FIVE_H, { kind: "unknown" }, NOW)?.text).toBe(
      "No forecast yet — too few recent reports",
    );
  });

  it("calls the race for the pace when it beats the reset", () => {
    // 0.29%/min: 38% left ≈ 131m < 155m to reset → out, warn (>1h away).
    const verdict = windowForecast(ramp(0.29, 5, 10, 62), FIVE_H, NOW);
    expect(verdict.kind).toBe("out");
    if (verdict.kind === "out") {
      expect(verdict.level).toBe("warn");
      expect(Math.abs(verdict.outAt - (NOW + 131 * MIN))).toBeLessThan(2 * MIN);
    }
  });

  it("goes critical inside the last hour", () => {
    const verdict = windowForecast(ramp(1, 5, 10, 88), FIVE_H, NOW);
    // 12% left at 1%/min → out in 12m.
    expect(verdict).toMatchObject({ kind: "out", level: "critical" });
  });

  it("forecasts windows with no known reset, without a comparison", () => {
    const window: UsageWindow = { usedPct: 30, resetsAt: null, windowMinutes: null };
    const verdict = windowForecast(
      ramp(0.01, 5, 60, 30, null),
      window,
      NOW,
    );
    expect(verdict).toMatchObject({ kind: "out" });
  });

  it("never computes a pace across a reset boundary", () => {
    // The reset MOVES — that is what makes this a boundary, and the fixture
    // has to say so. It used to leave `resetsAt` untouched on all four rows
    // and passed anyway, because the un-segmented slope happened to come out
    // negative: the test named segmentation and proved arithmetic.
    // The old instance ends between the first two rows — a reset can only
    // turn a window over once its clock has run out.
    const before = NOW - 35 * MIN;
    const after = NOW + 265 * MIN;
    const window: UsageWindow = { usedPct: 6, resetsAt: after, windowMinutes: 300 };
    const acrossReset = [
      report({ reportedAt: NOW - 40 * MIN, usedPct: 95, resetsAt: before }),
      report({ reportedAt: NOW - 30 * MIN, usedPct: 2, resetsAt: after }),
      report({ reportedAt: NOW - 15 * MIN, usedPct: 4, resetsAt: after }),
      report({ reportedAt: NOW, usedPct: 6, resetsAt: after }),
    ];
    // Only the post-reset segment counts: 2→6% over 30m — slow, survives.
    // Across the boundary the 95 would drag the pace negative, so a broken
    // segmentation reads as `unknown` rather than as this.
    expect(windowForecast(acrossReset, window, NOW)).toMatchObject({
      kind: "lasts",
    });
  });

  it("states the near-tie to the reset, but without a colour", () => {
    // Out lands ~1m short of the reset. The limit IS reached — saying
    // otherwise was the falsehood this replaced — but inside the margin the
    // projection cannot call a race, and a verdict that flickers at the
    // boundary is worse than none. So: `out` with no level.
    const verdict = windowForecast(ramp(0.2465, 5, 10, 62), FIVE_H, NOW);
    expect(verdict).toMatchObject({ kind: "out", level: null });
  });

  it("hides behind expiry", () => {
    const expired: UsageWindow = { ...FIVE_H, resetsAt: NOW - 1 };
    expect(windowForecast(ramp(0.5, 5, 10, 62), expired, NOW).kind).toBe(
      "unknown",
    );
  });
});

describe("instanceChanged", () => {
  // A window at 40%, ending at NOW; the next reading moves its end on.
  const prev = { usedPct: 40, resetsAt: NOW };
  const next = (reportedAt: number, usedPct: number, flightMs?: number, resetsAt = NOW + 300 * MIN) =>
    instanceChanged(prev, { reportedAt, usedPct, resetsAt, ...(flightMs !== undefined ? { flightMs } : {}) }, SEGMENT_DROP_PCT);

  it("turns a window over once its provider looked after the reset, and never before", () => {
    // Stamped at or after the reset, the jump alone says it: no fall needed.
    expect(next(NOW, 45, 0)).toBe(true);
    expect(next(NOW + MIN, 45)).toBe(true);
    // A session's reading 30 s before the reset that moved it on: the
    // provider looked then — a correction, whatever it says of the use.
    expect(next(NOW - 30_000, 45, 0)).toBe(false);
    expect(next(NOW - 30_000, 2, 0)).toBe(false);
    // A poll sent 5 s before the reset and answered before it: the same.
    expect(next(NOW - 5_000, 2, 3_000)).toBe(false);
  });

  it("takes a reading whose flight crossed the reset for the next window only when it refilled", () => {
    // Sent 5 s before, answered 2 s after: it may have been read either side.
    expect(next(NOW - 5_000, 1, 7_000)).toBe(true);
    // A correction of the old one moves the end on and keeps climbing.
    expect(next(NOW - 5_000, 45, 7_000, NOW + 2 * MIN)).toBe(false);
    // A point of wobble is no refill — the journal's own dip tolerance.
    expect(next(NOW - 5_000, 40 - SEGMENT_DROP_PCT, 7_000)).toBe(false);
    expect(next(NOW - 5_000, 40 - SEGMENT_DROP_PCT - 0.1, 7_000)).toBe(true);
    // An end that moved within jitter is the same window, refill or not.
    expect(next(NOW - 5_000, 1, 7_000, NOW + 30_000)).toBe(false);
  });

  it("takes an empty reading whose flight crossed the reset for the next window", () => {
    const idle = { usedPct: 0, resetsAt: NOW };
    const crossing = (usedPct: number) =>
      instanceChanged(idle, { reportedAt: NOW - 5_000, flightMs: 7_000, usedPct, resetsAt: NOW + 300 * MIN }, SEGMENT_DROP_PCT);
    expect(crossing(0)).toBe(true);
    expect(crossing(SIGNIFICANT_PCT)).toBe(false);
    // A provider that zeroed its window before moving its reset: the next
    // window's spend is paced on its own, not against the old one's 40%.
    const journal = [
      report({ reportedAt: NOW - 30 * MIN, usedPct: 40, resetsAt: NOW }),
      report({ reportedAt: NOW - 2 * MIN, usedPct: 0, resetsAt: NOW }),
      report({ reportedAt: NOW - 5_000, flightMs: 7_000, usedPct: 0, resetsAt: NOW + 300 * MIN }),
      report({ reportedAt: NOW + 10 * MIN, usedPct: 5, resetsAt: NOW + 300 * MIN }),
      report({ reportedAt: NOW + 20 * MIN, usedPct: 10, resetsAt: NOW + 300 * MIN }),
    ];
    expect(currentSegment(journal, {}).map((row) => row.usedPct)).toEqual([5, 10]);
  });

  it("gives a record from before flight was measured the old minute", () => {
    expect(next(NOW - 50_000, 2)).toBe(true);
    expect(next(NOW - 70_000, 2)).toBe(false);
    // Within it, only a refill says the window turned over.
    expect(next(NOW - 50_000, 45)).toBe(false);
  });
});

describe("windowInstances", () => {
  it("cuts a journal at every reset it turned over at, oldest first", () => {
    const at = (reportedAt: number, usedPct: number, resetsAt: number) => report({ reportedAt, usedPct, resetsAt });
    const first = NOW - 10 * 60 * MIN;
    const second = NOW - 5 * 60 * MIN;
    const journal = [at(first - 60 * MIN, 80, first), at(first - MIN, 97, first), at(first + MIN, 1, second), at(second - MIN, 40, second), at(NOW, 3, NOW + 5 * 60 * MIN)];
    expect(windowInstances(journal).map((instance) => instance.map((r) => r.usedPct))).toEqual([[80, 97], [1, 40], [3]]);
    expect(windowInstances([])).toEqual([]);
  });
});

describe("captions", () => {
  const out = windowForecast(ramp(0.29, 5, 10, 62), FIVE_H, NOW);
  const crit = windowForecast(ramp(1, 5, 10, 88), FIVE_H, NOW);
  const ok = windowForecast(ramp(0.1, 5, 10, 62), FIVE_H, NOW);

  it("names the thing you run into, and when, in the reset's own unit", () => {
    // The clause used to lead with a clock face and trail a MARGIN
    // ("~38h 25m before reset"), which is a derived quantity: the reset
    // countdown is already on this line, and nobody subtracts two clocks in
    // their head. A countdown to the run-out answers the question directly
    // and is comparable to its neighbour at a glance.
    const warn = windowVerdict(FIVE_H, out, NOW);
    expect(warn?.text).toMatch(/^Will hit the limit in ~.+$/);
    expect(warn?.text).not.toContain("before reset");
    // "the limit", not "100%": a percentage is a number, not an outcome.
    expect(warn?.text).not.toContain("100%");
    expect(warn?.level).toBe("warn");
    // Imminent takes the same shape — only the level moves.
    const critical = windowVerdict(FIVE_H, crit, NOW);
    expect(critical?.text).toMatch(/^Will hit the limit in ~/);
    expect(critical?.level).toBe("critical");
  });

  it("says the wall is here when there is nothing left to count down to", () => {
    // The one phrasing no fixture reached: every "critical" tail in the
    // suite still had minutes on the clock, so `formatCountdown` never
    // returned null and both spellings shipped unexercised.
    const reached: WindowForecast = { kind: "out", outAt: NOW, level: "critical" };
    expect(windowVerdict(FIVE_H, reached, NOW)).toEqual({ text: "Limit reached", level: "critical" });
    // The popover joins it into its own sentence — same fact, same phrase,
    // lower case because it continues rather than starts.
    expect(panelWindowLines(FIVE_H, reached, NOW)[0]).toEqual({
      text: "limit reached",
      level: "critical",
    });
  });

  it("tells a surviving window how much it has LEFT, not where its curve stops", () => {
    // "ends near 33%" named the number the line lands on. The reader is not
    // holding a line; they are holding a budget, so the useful quantity is
    // the headroom.
    const verdict = windowVerdict(FIVE_H, ok, NOW);
    expect(verdict?.text).toMatch(/^Won't hit the limit · ~\d+% left$/);
    expect(verdict?.level).toBeNull();
    // Through `formatPct`'s own "left" mode. Ceiling the complement by hand
    // rounds the wrong way: that mode ceils the USED side on purpose, so
    // `100 - ceil(endPct)` understates headroom where `ceil(100 - endPct)`
    // overstates it, and the two disagree by a point at every non-integer
    // landing.
    if (!("endPct" in ok) || typeof ok.endPct !== "number") throw new Error("expected a landing window");
    expect(verdict?.text).toContain(formatPct(ok.endPct, "left"));
  });

  it("separates an idle window from one it cannot read yet", () => {
    // Both used to be the same silence, so the state most windows are in for
    // their first minutes was indistinguishable from an account nobody is
    // using — and neither explained the burn plot's empty right half.
    const flat = windowForecast(ramp(0, 5, 10, 20), FIVE_H, NOW);
    expect(windowVerdict(FIVE_H, flat, NOW)?.text).toBe(
      "Not spending right now",
    );
    const blind = windowForecast(NO_REPORTS, FIVE_H, NOW);
    expect(blind.kind).toBe("unknown");
    expect(windowVerdict(FIVE_H, blind, NOW)?.text).toBe(
      "No forecast yet — too few recent reports",
    );
  });

  it("does not call landing exactly on the limit a warning", () => {
    // THE mis-signal. When the run-out lands inside the verdict margin of
    // the reset, the pace reaches ~100% right as the window renews — the
    // whole allowance used and nothing wasted, which is the BEST outcome.
    // It was painted amber and phrased "on pace to reach 100% by the reset",
    // one word away from the actual alarm ("on pace to hit 100%"), so the
    // reader could not tell the best case from the worst.
    const resetsAt = NOW + 180 * MIN;
    const window: UsageWindow = { usedPct: 62, resetsAt, windowMinutes: 300 };
    // Exhausts 177 minutes out, three before the reset: inside the 6-minute
    // margin a 5h window allows.
    const reports = ramp((100 - 62) / 177, 5, 10, 62, resetsAt);
    const forecast = windowForecast(reports, window, NOW);
    // It reaches the limit — `out`, and the sentence says so. What the
    // margin buys is the absence of a colour, not the inversion of the fact.
    expect(forecast).toMatchObject({ kind: "out", level: null });
    const verdict = windowVerdict(window, forecast, NOW);
    expect(verdict?.text).toMatch(/^Will hit the limit in ~/);
    expect(verdict?.level).toBeNull();
  });

  it("says nothing on the verdict line of a window that has reset", () => {
    expect(windowVerdict({ ...FIVE_H, resetsAt: NOW - MIN }, { kind: "unknown" }, NOW)).toBeNull();
  });

  it("tells the popover the run-out ahead of the reset, and the reset always", () => {
    expect(panelWindowLines(FIVE_H, ok, NOW)).toEqual([{ text: "resets in 2h 35m", level: null }]);
    const lines = panelWindowLines(FIVE_H, out, NOW);
    expect(lines.map((line) => line.level)).toEqual(["warn", null]);
    expect(lines[0]?.text).toMatch(/^hits the limit in ~/);
    // The wait after the run-out stays readable.
    expect(lines[1]?.text).toBe("resets in 2h 35m");
    // A window that has reset names no reset.
    expect(panelWindowLines({ ...FIVE_H, resetsAt: NOW - MIN }, { kind: "unknown" }, NOW)).toEqual([]);
  });
});

describe("accountWindowForecasts", () => {
  const reported = (windows: UsageWindow[]): AccountUsage => ({
    kind: "reported",
    windows,
    reportedAt: NOW - MIN,
    sourcePaneId: "pane-1",
  });

  it("is empty for an account that never reported", () => {
    expect(
      accountWindowForecasts(
        "opencode",
        { kind: "unavailable", reason: "api-key", reportedAt: NOW },
        new Map(),
        NOW,
      ).size,
    ).toBe(0);
  });

  it("pairs every window with its own series by the writer's key rule", () => {
    // codex's duration-less twins: same tuple, distinct ordinals — the
    // second must not read the first one's history.
    const windows: UsageWindow[] = [
      { usedPct: 88, resetsAt: NOW + 155 * MIN, windowMinutes: null },
      { usedPct: 12, resetsAt: NOW + 300 * MIN, windowMinutes: null },
    ];
    const keys = accountWindowKeys("codex", windows);
    const hotKey = present(keys.get(windows[0]), "the first window's key").key;
    const series = ramp(1, 5, 10, 88).map((entry) => ({
      ...entry,
      agent: "codex",
      windowMinutes: null,
    }));
    const rows = accountWindowForecasts(
      "codex",
      reported(windows),
      new Map([[hotKey, series]]),
      NOW,
    );
    expect(rows.size).toBe(2);
    const hot = present(rows.get(windows[0]), "the first window's row");
    expect(hot.key).toBe(hotKey);
    expect(hot.reports).toBe(series);
    expect(hot.forecast.kind).toBe("out");
    const quiet = present(rows.get(windows[1]), "the second window's row");
    expect(quiet.key).toBe(present(keys.get(windows[1]), "the second window's key").key);
    expect(quiet.key).not.toBe(hotKey);
    expect(quiet.reports).toBe(NO_REPORTS); // the shared frozen fallback
    expect(quiet.forecast).toEqual({ kind: "unknown" });
  });
});
