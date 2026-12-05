import { describe, expect, it, vi } from "vitest";
import {
  allowanceWindow,
  parseJsonRecord,
  percentWindow,
  reportedLimits,
  utcMonthBefore,
  windowBounds,
} from "./usage";

const at = (iso: string) => Date.parse(iso);
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

describe("windowBounds", () => {
  it("begins a window where its plugin says, not where its length would put it", () => {
    // A 31-day month named by its nominal 30: the stated start wins.
    expect(
      windowBounds({ resetsAt: at("2027-01-01T00:00Z"), startsAt: at("2026-12-01T00:00Z"), windowMinutes: 43_200 }),
    ).toEqual({ from: at("2026-12-01T00:00Z"), to: at("2027-01-01T00:00Z") });
  });

  it("puts a window with no stated start its length back from the reset", () => {
    const reset = at("2026-11-15T18:00Z");
    expect(windowBounds({ resetsAt: reset, windowMinutes: 300 })).toEqual({ from: reset - 5 * HOUR, to: reset });
  });

  it("places a window nowhere without a reset, or without a start and a length", () => {
    expect(windowBounds({ resetsAt: null, startsAt: at("2026-12-01T00:00Z"), windowMinutes: 43_200 })).toBeNull();
    expect(windowBounds({ resetsAt: at("2027-01-01T00:00Z"), windowMinutes: null })).toBeNull();
  });

  it("places a window of no time nowhere", () => {
    const reset = at("2027-01-01T00:00Z");
    expect(windowBounds({ resetsAt: reset, startsAt: reset, windowMinutes: null })).toBeNull();
    expect(windowBounds({ resetsAt: reset, startsAt: reset + DAY, windowMinutes: null })).toBeNull();
    expect(windowBounds({ resetsAt: reset, windowMinutes: 0 })).toBeNull();
  });
});

describe("utcMonthBefore", () => {
  it("goes back one calendar month, however many days it held", () => {
    const back = (reset: string) => {
      const from = utcMonthBefore(at(reset));
      return { from: new Date(from).toISOString(), days: (at(reset) - from) / DAY };
    };
    expect(back("2027-01-01T00:00:00.000Z")).toEqual({ from: "2026-12-01T00:00:00.000Z", days: 31 });
    expect(back("2027-03-01T00:00:00.000Z")).toEqual({ from: "2027-02-01T00:00:00.000Z", days: 28 });
    expect(back("2028-03-01T00:00:00.000Z")).toEqual({ from: "2028-02-01T00:00:00.000Z", days: 29 });
    expect(back("2027-05-01T00:00:00.000Z")).toEqual({ from: "2027-04-01T00:00:00.000Z", days: 30 });
  });

  it("keeps the time of day, and turns a day the earlier month lacks into its last", () => {
    expect(new Date(utcMonthBefore(at("2027-03-31T10:15:30.250Z"))).toISOString()).toBe("2027-02-28T10:15:30.250Z");
    expect(new Date(utcMonthBefore(at("2028-03-31T10:00:00Z"))).toISOString()).toBe("2028-02-29T10:00:00.000Z");
    expect(new Date(utcMonthBefore(at("2027-05-31T00:00:00Z"))).toISOString()).toBe("2027-04-30T00:00:00.000Z");
  });

  it("counts on the UTC calendar whatever zone the machine is in", () => {
    // In New York the reset is Mar 31, 20:00 EDT: a month counted on the
    // local calendar would clamp to Feb 28 and land an hour off on EST.
    vi.stubEnv("TZ", "America/New_York");
    try {
      expect(new Date(utcMonthBefore(at("2027-04-01T00:00:00Z"))).toISOString()).toBe("2027-03-01T00:00:00.000Z");
    } finally {
      vi.unstubAllEnvs();
    }
  });
});

describe("allowanceWindow", () => {
  it("carries the start its caller states, and none it does not", () => {
    const counts = { limit: "16000", used: "4000" };
    const reset = at("2027-01-01T00:00Z");
    expect(
      allowanceWindow(counts, { resetsAt: reset, windowMinutes: 43_200, startsAt: at("2026-12-01T00:00Z") }),
    ).toEqual({ usedPct: 25, resetsAt: reset, windowMinutes: 43_200, startsAt: at("2026-12-01T00:00Z") });
    expect(allowanceWindow(counts, { resetsAt: reset, windowMinutes: 43_200 })).not.toHaveProperty("startsAt");
  });
});

describe("percentWindow", () => {
  it("normalizes a percentage window, reset seconds → ms", () => {
    expect(
      percentWindow({ usedPct: 42.5, resetsAtSeconds: 1_792_360_000, windowMinutes: 300 }),
    ).toEqual({ usedPct: 42.5, resetsAt: 1_792_360_000_000, windowMinutes: 300 });
  });

  it("clamps the percentage and carries a scope only when given", () => {
    expect(
      percentWindow({ usedPct: 140, resetsAtSeconds: undefined, windowMinutes: null, scope: "opus" }),
    ).toEqual({ usedPct: 100, resetsAt: null, windowMinutes: null, scope: "opus" });
    expect(
      percentWindow({ usedPct: -3, resetsAtSeconds: "soon", windowMinutes: 10080 }),
    ).toEqual({ usedPct: 0, resetsAt: null, windowMinutes: 10080 });
  });

  it("is null without a usable percentage", () => {
    expect(percentWindow({ usedPct: undefined, resetsAtSeconds: 1, windowMinutes: 300 })).toBeNull();
    expect(percentWindow({ usedPct: "50", resetsAtSeconds: 1, windowMinutes: 300 })).toBeNull();
  });
});

describe("reportedLimits", () => {
  it("claims the windows as of `at`, leaving the source pane to the host", () => {
    const windows = [{ usedPct: 10, resetsAt: null, windowMinutes: 300 }];
    expect(reportedLimits(windows, 1234)).toEqual({
      kind: "reported",
      windows,
      reportedAt: 1234,
      sourcePaneId: "",
    });
    // Partial only when the source says so.
    expect(reportedLimits(windows, 1234, { partial: true })).toMatchObject({ partial: true });
    expect(reportedLimits(windows, 1234, { partial: false })).not.toHaveProperty("partial");
  });
});

describe("parseJsonRecord", () => {
  it("returns a JSON object", () => {
    expect(parseJsonRecord('{"a":1}')).toEqual({ a: 1 });
  });

  it("is null for broken JSON and for JSON that is not an object", () => {
    expect(parseJsonRecord("{ broken")).toBeNull();
    expect(parseJsonRecord("[1,2]")).toBeNull();
    expect(parseJsonRecord("null")).toBeNull();
    expect(parseJsonRecord('"text"')).toBeNull();
  });
});
