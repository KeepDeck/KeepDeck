import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { inZone } from "./calendar.testSupport";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import type { UsageStepLength } from "../../ipc/generated/usage/UsageStepLength";
import { agentLimits, DAY, HOUR, limitsStanding, MINUTE } from "../usage/limits.testSupport";
import { limitGroups } from "./limitRows";
import { limitsChartView, limitsTooltipView, type LimitsChartView } from "./limitsChartView";
import { replyOf, windowAnswer } from "./usageReply.testSupport";

const at = (iso: string) => new Date(iso).getTime();
// Sunday 18:19 in Nicosia; the week began Saturday 17:00 and resets the next.
const NOW = at("2026-11-15T18:19:00+02:00");
const WEEK_RESET = at("2026-11-21T17:00:00+02:00");
const WEEK_BEGAN = WEEK_RESET - 7 * DAY;
const WEEK: Partial<WindowStanding> = { usedPct: 3, resetsAt: WEEK_RESET, windowMinutes: 10_080 };
const FIVE_H_RESET = at("2026-11-15T18:49:00+02:00");
const FIVE_H: Partial<WindowStanding> = { usedPct: 17, resetsAt: FIVE_H_RESET, windowMinutes: 300 };

type Steps = Parameters<typeof windowAnswer>[1];
/** The two days of the week so far, by their tokens and cache reads. */
const days = (saturday: [number, number], sunday: [number, number]): Steps => [
  [WEEK_BEGAN, at("2026-11-15T00:00:00+02:00"), ...saturday],
  [at("2026-11-15T00:00:00+02:00"), at("2026-11-16T00:00:00+02:00"), ...sunday],
];

/** The chart of one codex window, in Nicosia, or null where it has none;
 * `asked` is how far the window it was answered for is from it, `step` how
 * the answer tells it. */
function chartOf(window: Partial<WindowStanding>, { steps = [], step = "day", now = NOW, asked = 0 }: { steps?: Steps; step?: UsageStepLength; now?: number; asked?: number } = {}) {
  const drawn: (LimitsChartView | null)[] = [];
  inZone("Asia/Nicosia", () => {
    const standing = limitsStanding([agentLimits("codex", [window], { reportedAt: now - MINUTE })], now);
    const to = (window.resetsAt ?? now) + asked;
    const from = to - (window.windowMinutes ?? 0) * MINUTE;
    const [group] = limitGroups(standing, replyOf([windowAnswer({ agent: "codex", from, to }, steps, step)]));
    drawn.push(limitsChartView(present(group?.rows[0], "the window's row"), now));
  });
  return drawn[0] ?? null;
}
const chart = (...input: Parameters<typeof chartOf>) => present(chartOf(...input), "a chart");

/** Four readings over the last six hours, `step` percent apart. */
const climb = (step: number) => [0, 2, 4, 6].map((hours, index) => ({ at: NOW - (6 - hours) * HOUR, usedPct: 3 + index * step }));

describe("the Limits chart", () => {
  it("names the window's start, its reset and now on the reader's calendar", () => {
    const view = chart(WEEK);
    expect([view.start, view.end, view.now.label]).toEqual(["started Nov 14, 17:00", "resets Nov 21, 17:00", "now · Nov 15, 18:19"]);
    expect(view.now.x).toBeCloseTo((NOW - WEEK_BEGAN) / (7 * DAY));
  });

  it("cuts the week at local midnights, and names each day wide enough to carry one", () => {
    const view = chart(WEEK);
    // Seven midnights inside a week that starts at 17:00.
    expect(view.grid).toHaveLength(7);
    expect(view.grid[0]).toBeCloseTo(7 / (7 * 24));
    // The seven-hour sliver of Saturday carries no name; every whole day does.
    expect(view.ticks.map((tick) => tick.label)).toEqual(["Nov 15", "Nov 16", "Nov 17", "Nov 18", "Nov 19", "Nov 20", "Nov 21"]);
  });

  it("puts a 5h window on its own clock, by the hour", () => {
    const view = chart(FIVE_H);
    expect([view.start, view.end]).toEqual(["started Nov 15, 13:49", "resets Nov 15, 18:49"]);
    expect(view.ticks.map((tick) => tick.label)).toEqual(["14:00", "15:00", "16:00", "17:00", "18:00"]);
  });

  it("knows this machine's usage on the same days, tokens and cache reads apart, for the hover card to say", () => {
    const view = chart(WEEK, { steps: days([1_200_000, 30_000_000], [4_000, 0]) });
    expect(view.usage.map((step) => step.note)).toEqual(["This machine that day: 1.2M tokens · cache reads 30M", "This machine that day: 4k tokens"]);
    // Saturday's step starts where the week does, not at midnight.
    expect(view.usage[0]?.x0).toBe(0);
    expect(view.usage[1]?.x0).toBeCloseTo(7 / (7 * 24));
  });

  it("calls a step what the answer told it as, whatever the grid is cut in", () => {
    const view = chart(WEEK, { step: "hour", steps: days([5, 0], [4_000, 0]) });
    expect(view.grid).toHaveLength(7);
    expect(view.usage.map((step) => step.note)).toEqual(["This machine that hour: 5 tokens", "This machine that hour: 4k tokens"]);
  });

  it("names a step that only read from the cache, and says nothing where no step used anything", () => {
    expect(chart(WEEK, { steps: days([0, 0], [0, 700]) }).usage.map((step) => step.note)).toEqual([
      "This machine that day: 0 tokens", "This machine that day: 0 tokens · cache reads 700",
    ]);
    expect(chart(WEEK, { steps: days([0, 0], [0, 0]) }).usage).toEqual([]);
    expect(chart({ ...WEEK, scope: "opus" }, { steps: days([5, 5], [5, 5]) }).usage).toEqual([]);
  });

  it("draws the readings against the limit, and the pace from the newest of them", () => {
    const end = { at: NOW + 2 * DAY, usedPct: 100 };
    const { geometry } = chart({
      ...WEEK, usedPct: 13.2, observed: climb(3.4), forecast: { kind: "out", outAt: end.at, urgency: "warn" }, paceEnds: end,
    }).current;
    expect(geometry.observed.map((point) => [point.at, point.y])).toEqual(climb(3.4).map((value) => [value.at, value.usedPct / 100]));
    expect(geometry.projected?.[0]).toEqual(geometry.observed[3]);
    expect(geometry.projected?.[1]).toMatchObject({ ...end, y: 1 });
  });

  it("names where the pace takes the window: the limit and when, or what is left at the reset", () => {
    const outAt = at("2026-11-17T09:30:00+02:00");
    const out = chart({
      ...WEEK, usedPct: 13.2, observed: climb(3.4), forecast: { kind: "out", outAt, urgency: "warn" }, paceEnds: { at: outAt, usedPct: 100 },
    }).current.end;
    expect(out).toMatchObject({ pct: 100, label: "limit ~Nov 17, 09:30", side: "after", below: true, className: "usage-level--warn" });
    // A gentle one ends at the reset with its headroom.
    const lasts = chart({
      ...WEEK, usedPct: 3.3, observed: climb(0.1), forecast: { kind: "lasts", outAt: NOW + 60 * DAY, endPct: 10.5 }, paceEnds: { at: WEEK_RESET, usedPct: 10.5 },
    }).current.end;
    expect(lasts).toEqual({ x: 1, pct: 10.5, label: "~89% left at reset", side: "before", below: false });
  });

  it("keeps the now label inside the plot: before the line near the right edge, after it elsewhere", () => {
    // Now, a day in: its name follows the line.
    expect(chart(WEEK).now.side).toBe("after");
    // Near the reset it goes before the line, not past the edge.
    expect(chart({ ...FIVE_H, resetsAt: NOW + 10 * MINUTE }).now.side).toBe("before");
  });

  it("names now at the foot of its line where the forecast or the only report is named at the top", () => {
    const outIn = (ms: number) => {
      const end = { at: NOW + ms, usedPct: 100 };
      return chart({ ...WEEK, usedPct: 99, observed: climb(32), forecast: { kind: "out", outAt: end.at, urgency: "critical" }, paceEnds: end }).now.low;
    };
    // On one side of both points a name's own width apart is enough.
    expect([outIn(30 * MINUTE), outIn(2 * DAY)]).toEqual([true, false]);
    // Past the middle the limit's name turns back towards now's.
    expect([outIn(3.3 * DAY), outIn(4 * DAY)]).toEqual([true, false]);
    // What is left at the reset is named low in the plot: the top is free.
    const lasts = { ...WEEK, resetsAt: NOW + DAY, usedPct: 30, observed: climb(9) };
    expect(chart({ ...lasts, forecast: { kind: "lasts", outAt: NOW + 9 * DAY, endPct: 40 }, paceEnds: { at: NOW + DAY, usedPct: 40 } }).now.low).toBe(false);
    expect([chart({ ...WEEK, usedPct: 97 }).now.low, chart(WEEK).now.low]).toEqual([true, false]);
  });

  it("draws nothing read before the window began, when it was refilled before its time", () => {
    const before = { at: WEEK_BEGAN - HOUR, usedPct: 60 };
    const { geometry } = chart({ ...WEEK, usedPct: 13.2, observed: [before, ...climb(3.4)] }).current;
    expect(geometry.observed.map((point) => point.at)).toEqual(climb(3.4).map((value) => value.at));
    // With one report of its own it has one, whatever came before.
    expect(chart({ ...WEEK, observed: [before, { at: NOW - HOUR, usedPct: 3 }] }).current.lone).not.toBeNull();
  });

  it("stands a lone reading where it was read, not at now, and says it is the only one", () => {
    const readAt = NOW - 3 * HOUR;
    const view = chart({ ...WEEK, readAt });
    const x = (readAt - WEEK_BEGAN) / (7 * DAY);
    expect(view.current.geometry).toEqual({ observed: [{ x, y: 0.03, at: readAt, usedPct: 3 }], projected: null });
    expect(view.current.lone).toEqual({ x, pct: 3, label: "1 report so far", side: "after" });
    expect(view.summary).toMatch(/; 1 report so far$/);
    // No usage on this machine: nothing for the card to say of it.
    expect(view.usage).toEqual([]);
  });

  it("stands a reading from before the window at the window's start", () => {
    // A poll sent before the reset and answered after it carries the new
    // window's figure under the old one's clock.
    const { geometry } = chart({ ...WEEK, readAt: WEEK_BEGAN - 1_000, observed: [] }).current;
    expect(geometry.observed).toEqual([{ x: 0, y: 0.03, at: WEEK_BEGAN, usedPct: 3 }]);
  });

  it("counts the reports rather than inferring one from a chart that did not draw", () => {
    // Two reports at now draw no line either — but they are two.
    const view = chart({ ...WEEK, observed: [{ at: NOW, usedPct: 3 }, { at: NOW, usedPct: 3 }] });
    expect(view.current.lone).toBeNull();
    expect(view.summary).not.toContain("report so far");
  });

  it("dates the instant under inspection, and says this machine's usage on that day while there is one", () => {
    const view = chart(WEEK, { steps: days([0, 0], [4_000, 0]) });
    inZone("Asia/Nicosia", () => {
      const sunday = { x: 0.15, y: 0.03, at: at("2026-11-15T12:00:00+02:00"), usedPct: 3, kind: "observed" as const };
      expect(limitsTooltipView(view, sunday)).toEqual({
        kind: "observed", label: "Nov 15, 12:00", source: "Observed", value: "3% used", note: "This machine that day: 4k tokens",
      });
      // A projected Thursday has no usage yet: nothing is said of it.
      const thursday = { x: 0.7, y: 0.4, at: at("2026-11-19T12:00:00+02:00"), usedPct: 40, kind: "projected" as const };
      expect(limitsTooltipView(view, thursday)).toMatchObject({ label: "Nov 19, 12:00", source: "Projected", note: null });
    });
  });

  it("reads the last step at the plot's right edge, where it ends at the reset", () => {
    // Now is in the 5h window's last hour: its last step runs to the reset.
    const lastHour = at("2026-11-15T18:00:00+02:00");
    // The reset may have moved since it was asked for: its own end counts.
    for (const asked of [0, -30_000]) {
      const view = chart(FIVE_H, { asked, step: "hour", steps: [[lastHour - HOUR, lastHour, 5, 0], [lastHour, FIVE_H_RESET + asked, 900, 0]] });
      expect(view.usage[view.usage.length - 1]?.x1).toBe(1);
      inZone("Asia/Nicosia", () => {
        const edge = { x: 1, y: 0.2, at: FIVE_H_RESET, usedPct: 20, kind: "projected" as const };
        expect(limitsTooltipView(view, edge).note).toBe("This machine that hour: 900 tokens");
      });
    }
  });

  it("draws a calendar month from where it began, every day of it", () => {
    // Dec 5 in Nicosia, inside a monthly allowance on the UTC calendar: Dec 1
    // to Jan 1, 31 days — its nominal 30 would start it a day late.
    const month = { usedPct: 3, beginsAt: at("2026-12-01T00:00:00Z"), resetsAt: at("2027-01-01T00:00:00Z"), windowMinutes: 43_200 };
    const view = chart(month, { now: at("2026-12-05T12:00:00+02:00") });
    expect([view.start, view.end]).toEqual(["started Dec 1, 02:00", "resets Jan 1, 02:00"]);
    // A local midnight for every day from Dec 2 to Jan 1.
    expect(view.grid).toHaveLength(31);
  });

  it("names every n-th day of a long window rather than none", () => {
    const view = chart({ usedPct: 10, resetsAt: NOW + 20 * DAY, windowMinutes: 43_200 });
    expect(view.grid.length).toBeGreaterThan(28);
    expect(view.ticks.length).toBeGreaterThan(5);
    expect(view.ticks.length).toBeLessThanOrEqual(10);
  });

  it("has no clock to draw on for a window without a span", () => {
    expect(chartOf({ ...WEEK, resetsAt: null })).toBeNull();
    expect(chartOf({ ...WEEK, resetsAt: NOW - 1, over: true })).toBeNull();
  });
});
