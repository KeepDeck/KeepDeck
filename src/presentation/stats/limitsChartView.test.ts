import { describe, expect, it } from "vitest";
import type { UsageWindow } from "../../domain/usage";
import { usageEvent } from "../../domain/usage/history/event.testSupport";
import { providerWindowGroups } from "../../domain/usage/providerWindows";
import { accountWindowKeys, type WindowReport } from "../../domain/usage/reportJournal";
import { inZone } from "../../domain/usage/time.testSupport";
import { present } from "@keepdeck/plugin-api/testing";
import { limitsChartView, limitsTooltipView } from "./limitsChartView";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const at = (iso: string) => new Date(iso).getTime();
// Sunday 18:19 in Nicosia; the week began Saturday 17:00 and resets the next.
const NOW = at("2026-11-15T18:19:00+02:00");
const WEEK: UsageWindow = { usedPct: 3, resetsAt: at("2026-11-21T17:00:00+02:00"), windowMinutes: 10_080 };
const FIVE_H: UsageWindow = { usedPct: 17, resetsAt: at("2026-11-15T18:49:00+02:00"), windowMinutes: 300 };
const WEEK_RESET = at("2026-11-21T17:00:00+02:00");

function chart(over: { windows?: UsageWindow[]; journal?: WindowReport[]; events?: Parameters<typeof usageEvent>[0][]; now?: number } = {}) {
  const now = over.now ?? NOW;
  const windows = over.windows ?? [FIVE_H, WEEK];
  const keys = accountWindowKeys("codex", windows);
  const byKey = new Map<string, WindowReport[]>();
  // The journal is the charted window's: the week when there is one.
  const charted = windows.find((window) => window.windowMinutes === WEEK.windowMinutes) ?? windows[0];
  if (over.journal && charted) byKey.set(present(keys.get(charted), "the charted window's key").key, over.journal);
  let view: ReturnType<typeof limitsChartView> = null;
  inZone("Asia/Nicosia", () => {
    const [group] = providerWindowGroups(
      new Map([["codex", { kind: "reported", reportedAt: now - 60_000, sourcePaneId: "", windows }]]),
      (over.events ?? []).map((event) => usageEvent({ agent: "codex", ...event })),
      byKey,
      now,
    );
    const rows = group?.rows ?? [];
    const main = rows.find((row) => row.window === WEEK) ?? rows[0];
    if (main) view = limitsChartView(main, now);
  });
  return view as ReturnType<typeof limitsChartView>;
}

describe("the Limits chart", () => {
  it("names the window's start, its reset and now on the reader's calendar", () => {
    const view = present(chart(), "a chart");
    expect([view.start, view.end, view.now.label]).toEqual(["started Nov 14, 17:00", "resets Nov 21, 17:00", "now · Nov 15, 18:19"]);
    expect(view.now.x).toBeCloseTo((NOW - (WEEK_RESET - 7 * DAY)) / (7 * DAY));
  });

  it("cuts the week at local midnights, and names each day wide enough to carry one", () => {
    const view = present(chart(), "a chart");
    // Seven midnights inside a week that starts at 17:00.
    expect(view.grid).toHaveLength(7);
    expect(view.grid[0]).toBeCloseTo(7 / (7 * 24));
    // The seven-hour sliver of Saturday carries no name; every whole day does.
    expect(view.ticks.map((tick) => tick.label)).toEqual(["Nov 15", "Nov 16", "Nov 17", "Nov 18", "Nov 19", "Nov 20", "Nov 21"]);
  });

  it("puts a 5h window on its own clock, by the hour", () => {
    const view = present(chart({ windows: [FIVE_H] }), "a chart");
    expect([view.start, view.end]).toEqual(["started Nov 15, 13:49", "resets Nov 15, 18:49"]);
    expect(view.ticks.map((tick) => tick.label)).toEqual(["14:00", "15:00", "16:00", "17:00", "18:00"]);
  });

  it("knows this machine's usage on the same days, for the hover card to say", () => {
    const view = present(
      chart({
        events: [
          { occurredAt: at("2026-11-15T10:00:00+02:00"), costUsd: 1, tokens: { input: 4_000 } },
          // Dear but small: money is not what is said.
          { occurredAt: at("2026-11-14T20:00:00+02:00"), costUsd: 90, tokens: { input: 1_000, cacheRead: 50_000 } },
          { occurredAt: at("2026-11-14T12:00:00+02:00"), tokens: { input: 50_000 } }, // before the week began
        ],
      }),
      "a chart",
    );
    // Tokens, not money: a limit counts work.
    expect(view.usage.map((step) => step.note)).toEqual(["This machine that day: 1k tokens", "This machine that day: 4k tokens"]);
    // Saturday's step starts where the week does, not at midnight.
    expect(view.usage[0]?.x0).toBe(0);
    expect(view.usage[1]?.x0).toBeCloseTo(7 / (7 * 24));
  });

  it("names where the pace takes the window: the limit and when, or what is left at the reset", () => {
    // A steep climb: 3% to 13% over the last six hours of reports.
    const steep: WindowReport[] = [0, 2, 4, 6].map((hours, index) => ({
      agent: "codex", windowMinutes: 10_080, usedPct: 3 + index * 3.4, reportedAt: NOW - (6 - hours) * HOUR, resetsAt: WEEK_RESET,
    }));
    const out = present(chart({ windows: [{ ...WEEK, usedPct: 13.2 }], journal: steep }), "a chart").current.end;
    expect(out).toMatchObject({ pct: 100, side: "after", below: true, className: "usage-level--warn" });
    expect(out?.label).toMatch(/^limit ~/);
    // A gentle one ends at the reset with its headroom.
    const gentle: WindowReport[] = [0, 2, 4, 6].map((hours, index) => ({
      agent: "codex", windowMinutes: 10_080, usedPct: 3 + index * 0.1, reportedAt: NOW - (6 - hours) * HOUR, resetsAt: WEEK_RESET,
    }));
    const lasts = present(chart({ windows: [{ ...WEEK, usedPct: 3.3 }], journal: gentle }), "a chart").current.end;
    expect(lasts).toMatchObject({ x: 1, side: "before" });
    expect(lasts?.label).toMatch(/^~\d+% left at reset$/);
  });

  it("keeps the now label inside the plot: before the line near the right edge, after it elsewhere", () => {
    const view = present(chart(), "a chart");
    // Now, a day in: its name follows the line.
    expect(view.now.side).toBe("after");
    // Near the reset it goes before the line, not past the edge.
    expect(present(chart({ windows: [{ ...FIVE_H, resetsAt: NOW + 10 * 60_000 }] }), "a chart").now.side).toBe("before");
  });


  it("stands a lone reading where it was read, not at now", () => {
    let view: ReturnType<typeof limitsChartView> = null;
    inZone("Asia/Nicosia", () => {
      const [group] = providerWindowGroups(
        new Map([["codex", { kind: "reported", reportedAt: NOW - 3 * HOUR, sourcePaneId: "", windows: [WEEK] }]]),
        [],
        new Map(),
        NOW,
      );
      const row = group?.rows[0];
      if (row) view = limitsChartView(row, NOW);
    });
    const chartView = present(view as ReturnType<typeof limitsChartView>, "a chart");
    const x = (NOW - 3 * HOUR - (WEEK_RESET - 7 * DAY)) / (7 * DAY);
    expect(chartView.current.geometry.observed).toEqual([{ x, y: 0.03, at: NOW - 3 * HOUR, usedPct: 3 }]);
    expect(chartView.current.geometry.projected).toBeNull();
    // And says it is the only one — to the eye, and in the chart's name.
    expect(chartView.current.lone).toEqual({ x, pct: 3, label: "1 report so far", side: "after" });
    expect(chartView.summary).toMatch(/; 1 report so far$/);
    // No usage on this machine: nothing for the card to say of it.
    expect(chartView.usage).toEqual([]);
  });

  it("dates the instant under inspection, and says this machine's usage on that day while there is one", () => {
    const view = present(
      chart({ events: [{ occurredAt: at("2026-11-15T10:00:00+02:00"), tokens: { input: 4_000 } }] }),
      "a chart",
    );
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
    const view = present(chart({ windows: [FIVE_H], events: [{ occurredAt: NOW - 10 * 60_000, tokens: { input: 900 } }] }), "a chart");
    const last = view.usage[view.usage.length - 1];
    expect(last?.x1).toBe(1);
    inZone("Asia/Nicosia", () => {
      const edge = { x: 1, y: 0.2, at: FIVE_H.resetsAt ?? 0, usedPct: 20, kind: "projected" as const };
      expect(limitsTooltipView(view, edge).note).toBe("This machine that hour: 900 tokens");
    });
  });

  it("counts the reports rather than inferring one from a chart that did not draw", () => {
    // Two reports at now draw no line either — but they are two.
    const twin: WindowReport[] = [1, 2].map(() => ({ agent: "codex", windowMinutes: 10_080, usedPct: 3, reportedAt: NOW, resetsAt: WEEK_RESET }));
    const view = present(chart({ windows: [WEEK], journal: twin }), "a chart");
    expect(view.current.lone).toBeNull();
    expect(view.summary).not.toContain("report so far");
  });

  it("draws a calendar month from the start its plugin stated, every day of it", () => {
    // Dec 5 in Nicosia, inside a monthly allowance on the UTC calendar: Dec 1
    // to Jan 1, 31 days — its nominal 30 would start it a day late.
    const month: UsageWindow = {
      usedPct: 3,
      resetsAt: at("2027-01-01T00:00:00Z"),
      startsAt: at("2026-12-01T00:00:00Z"),
      windowMinutes: 43_200,
    };
    const view = present(chart({ windows: [month], now: at("2026-12-05T12:00:00+02:00") }), "a chart");
    expect([view.start, view.end]).toEqual(["started Dec 1, 02:00", "resets Jan 1, 02:00"]);
    // A local midnight for every day from Dec 2 to Jan 1.
    expect(view.grid).toHaveLength(31);
  });

  it("draws only this window's readings, though a poll across the reset filed the last one's beside them", () => {
    // December polled every five minutes; a poll sent at Dec 31, 23:59:59
    // and answered after midnight carries January's 0% and Feb 1 reset,
    // stamped before December ended: the journal keeps December's readings
    // in January's segment — enough of them that thinning the drawn line
    // over the lot would leave January one point.
    const january: UsageWindow = {
      usedPct: 4,
      resetsAt: at("2027-02-01T00:00:00Z"),
      startsAt: at("2027-01-01T00:00:00Z"),
      windowMinutes: 43_200,
    };
    const report = (reportedAt: number, usedPct: number, resetsAt: string): WindowReport => ({
      agent: "codex", windowMinutes: 43_200, usedPct, reportedAt, resetsAt: at(resetsAt),
    });
    const december = Array.from({ length: 650 }, (_, index) =>
      report(at("2026-12-31T23:55:00Z") - (649 - index) * 5 * 60_000, 1, "2027-01-01T00:00:00Z"),
    );
    const journal = [
      ...december,
      report(at("2026-12-31T23:59:59Z"), 0, "2027-02-01T00:00:00Z"),
      report(at("2027-01-01T00:10:00Z"), 2, "2027-02-01T00:00:00Z"),
      report(at("2027-01-01T00:20:00Z"), 4, "2027-02-01T00:00:00Z"),
    ];
    const view = present(chart({ windows: [january], journal, now: at("2027-01-01T00:30:00Z") }), "a chart");
    expect(view.current.geometry.observed.map((point) => [new Date(point.at).toISOString(), point.usedPct])).toEqual([
      ["2027-01-01T00:10:00.000Z", 2],
      ["2027-01-01T00:20:00.000Z", 4],
    ]);
    expect(view.current.lone).toBeNull();
    // Ten minutes in, January has one reading of its own: said as the only
    // one, however many December left in the segment.
    const early = present(chart({ windows: [january], journal: journal.slice(0, 652), now: at("2027-01-01T00:12:00Z") }), "a chart");
    expect(early.current.lone?.label).toBe("1 report so far");
    // Before any reading of its own, the account's figure — January's 0%,
    // answered under December's clock — stands at January's start, not in
    // December.
    const first = present(
      chart({ windows: [{ ...january, usedPct: 0 }], journal: journal.slice(0, 651), now: at("2027-01-01T00:00:30Z") }),
      "a chart",
    );
    expect(first.current.geometry.observed.map((point) => new Date(point.at).toISOString())).toEqual(["2027-01-01T00:00:00.000Z"]);
  });

  it("names every n-th day of a long window rather than none", () => {
    const month: UsageWindow = { usedPct: 10, resetsAt: NOW + 20 * DAY, windowMinutes: 30 * 24 * 60 };
    const view = present(chart({ windows: [month] }), "a chart");
    expect(view.grid.length).toBeGreaterThan(28);
    expect(view.ticks.length).toBeGreaterThan(5);
    expect(view.ticks.length).toBeLessThanOrEqual(10);
  });

  it("has no clock to draw on for a window without a span", () => {
    let view: ReturnType<typeof limitsChartView> | undefined;
    inZone("Asia/Nicosia", () => {
      const [group] = providerWindowGroups(
        new Map([["codex", { kind: "reported", reportedAt: NOW, sourcePaneId: "", windows: [{ ...WEEK, resetsAt: null }] }]]),
        [],
        new Map(),
        NOW,
      );
      const row = group?.rows[0];
      if (row) view = limitsChartView(row, NOW);
    });
    expect(view).toBeNull();
  });
});
