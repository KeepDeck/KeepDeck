import { describe, expect, it } from "vitest";
import {
  contextLevel,
  modelLabel,
  formatAge,
  formatStep,
  formatElapsed,
  formatCountdown,
  formatMoment,
  formatPct,
  formatShare,
  formatTimestamp,
  formatTokens,
  formatUsd,
} from "./format";
import { inZone } from "./time.testSupport";

describe("contextLevel", () => {
  it("goes amber at 75 and red at 90", () => {
    expect(contextLevel(74)).toBe("ok");
    expect(contextLevel(75)).toBe("warn");
    expect(contextLevel(90)).toBe("critical");
  });
});

describe("formatCountdown", () => {
  const NOW = 1_000_000_000_000;
  it("scales through minutes, hours and days", () => {
    expect(formatCountdown(NOW + 30_000, NOW)).toBe("1m");
    expect(formatCountdown(NOW + 45 * 60_000, NOW)).toBe("45m");
    expect(formatCountdown(NOW + 130 * 60_000, NOW)).toBe("2h 10m");
    expect(formatCountdown(NOW + 50 * 3_600_000, NOW)).toBe("2d 2h");
  });

  it("is null for unknown or passed resets", () => {
    expect(formatCountdown(null, NOW)).toBeNull();
    expect(formatCountdown(NOW, NOW)).toBeNull();
    expect(formatCountdown(NOW - 1, NOW)).toBeNull();
  });
});

describe("formatShare", () => {
  it("rounds a share to a whole percent", () => {
    expect([formatShare(0), formatShare(0.2189), formatShare(0.685), formatShare(1)]).toEqual(["0%", "22%", "69%", "100%"]);
  });

  it("never rounds a sliver to nothing or a near-whole to everything", () => {
    expect([formatShare(0.0017), formatShare(0.0049), formatShare(0.005)]).toEqual(["<1%", "<1%", "1%"]);
    expect([formatShare(0.9949), formatShare(0.995), formatShare(0.9999)]).toEqual(["99%", ">99%", ">99%"]);
  });
});

describe("formatPct", () => {
  it("runs in the direction the user picked", () => {
    expect(formatPct(41.6, "used")).toBe("42%");
    expect(formatPct(41.6, "left")).toBe("58% left");
  });

  it("ceils used like the CLIs' own panels — never understates", () => {
    expect(formatPct(4.2, "used")).toBe("5%");
    expect(formatPct(4.2, "left")).toBe("95% left");
    expect(formatPct(100, "used")).toBe("100%");
  });
});

describe("formatAge", () => {
  const NOW = 1_000_000_000_000;
  it("formats coarse ages", () => {
    expect(formatAge(NOW - 5000, NOW)).toBe("now");
    expect(formatAge(NOW - 3 * 60_000, NOW)).toBe("3m ago");
    expect(formatAge(NOW - 2 * 3_600_000, NOW)).toBe("2h ago");
  });

  it("drops only the suffix in the bare form — thresholds never fork", () => {
    expect(formatAge(NOW - 5000, NOW, "bare")).toBe("now");
    expect(formatAge(NOW - 3 * 60_000, NOW, "bare")).toBe("3m");
    expect(formatAge(NOW - 2 * 86_400_000, NOW, "bare")).toBe("2d");
  });
});

describe("formatTimestamp", () => {
  // Local-calendar instants, so the suite holds in any timezone.
  const at = (y: number, m: number, d: number, h = 0, min = 0) =>
    new Date(y, m - 1, d, h, min).getTime();

  it("today's entries show the clock time", () => {
    expect(formatTimestamp(at(2026, 8, 15, 14, 32), at(2026, 8, 15, 20, 0))).toBe(
      "14:32",
    );
    // Midnight is the boundary, not midnight-ish: the same calendar day
    // keeps the clock even at 00:01.
    expect(formatTimestamp(at(2026, 8, 15, 0, 1), at(2026, 8, 15, 23, 59))).toBe(
      "00:01",
    );
  });

  it("older entries show the plain date, zero-padded", () => {
    expect(formatTimestamp(at(2026, 8, 14, 22, 0), at(2026, 8, 15, 0, 1))).toBe(
      "14.08",
    );
    expect(formatTimestamp(at(2026, 7, 31, 9, 0), at(2026, 8, 1, 9, 0))).toBe(
      "31.07",
    );
    expect(formatTimestamp(at(2026, 3, 5, 9, 0), at(2026, 3, 6, 9, 0))).toBe(
      "05.03",
    );
    // "Today" is the same CALENDAR day, not the same date number: a
    // month-old entry matching today's date-of-month still shows its date.
    expect(formatTimestamp(at(2026, 7, 15, 14, 0), at(2026, 8, 15, 20, 0))).toBe(
      "15.07",
    );
  });
});

describe("formatStep", () => {
  it("labels an hour on the reader's clock, half-hour zones included", () => {
    inZone("Asia/Kolkata", () => {
      const at = Date.parse("2026-07-22T14:00:00+05:30");
      expect(formatStep(at, "hour")).toBe("14:00");
      expect(formatStep(at, "hour", "long")).toBe("Jul 22, 14:00");
    });
  });

  it("labels a day by the reader's calendar date, its weekday in the long form", () => {
    inZone("Asia/Nicosia", () => {
      // Local midnight is the previous day in UTC; the label is the local day.
      const midnight = Date.parse("2026-11-08T00:00:00+02:00");
      expect(formatStep(midnight, "day")).toBe("Nov 8");
      expect(formatStep(midnight, "day", "long")).toBe("Sun, Nov 8, 2026");
    });
  });
});

describe("formatUsd", () => {
  it("rounds before choosing the format, so the grouping boundary holds", () => {
    expect(formatUsd(999.99)).toBe("$999.99");
    expect(formatUsd(999.995)).toBe("$1,000"); // toFixed would say "1000.00"
    expect(formatUsd(1_000)).toBe("$1,000");
    expect(formatUsd(5258.27)).toBe("$5,258");
  });

  it("never renders a positive amount as free", () => {
    expect(formatUsd(0)).toBe("$0.00");
    expect(formatUsd(0.00004)).toBe("<$0.0001"); // toFixed(4) would say $0.0000
    expect(formatUsd(0.0004)).toBe("$0.0004");
    expect(formatUsd(0.25, { approx: true })).toBe("≈$0.25");
  });
});

describe("modelLabel", () => {
  it("names a model by the catalogue, else by its key, else as unknown", () => {
    expect(modelLabel("anthropic/claude-opus-5-5", "Claude Opus 5.5")).toBe("Claude Opus 5.5");
    expect(modelLabel("kimi/k3")).toBe("kimi/k3");
    expect(modelLabel("", "")).toBe("Unknown model");
    expect(modelLabel(undefined)).toBe("Unknown model");
  });
});

describe("formatTokens", () => {
  it("keeps sub-thousand counts exact", () => {
    expect(formatTokens(0)).toBe("0");
    expect(formatTokens(812)).toBe("812");
    expect(formatTokens(999)).toBe("999");
    expect(formatTokens(1499.6)).toBe("1.5k"); // rounds at the thousands scale
  });

  it("abbreviates thousands and millions, dropping a whole-number decimal", () => {
    expect(formatTokens(1000)).toBe("1k");
    expect(formatTokens(1500)).toBe("1.5k");
    expect(formatTokens(15_500)).toBe("15.5k");
    expect(formatTokens(262_144)).toBe("262.1k");
    expect(formatTokens(1_200_000)).toBe("1.2M");
    expect(formatTokens(1_048_576)).toBe("1M");
  });

  it("promotes k→M at the boundary so nothing renders as 1000k", () => {
    expect(formatTokens(999_000)).toBe("999k");
    expect(formatTokens(999_999)).toBe("1M");
  });

  it("abbreviates billions past the M boundary", () => {
    expect(formatTokens(1_200_000_000)).toBe("1.2B");
    expect(formatTokens(5_044_500_000)).toBe("5B");
    expect(formatTokens(123_456_000_000)).toBe("123.5B");
  });

  it("promotes M→B at the boundary so nothing renders as 1000M", () => {
    expect(formatTokens(999_000_000)).toBe("999M");
    expect(formatTokens(999_949_999)).toBe("999.9M");
    expect(formatTokens(999_950_000)).toBe("1B");
  });

  it("promotes B→T at the boundary — the ladder names a trillion", () => {
    expect(formatTokens(999_000_000_000)).toBe("999B");
    expect(formatTokens(999_950_000_000)).toBe("1T");
    expect(formatTokens(1e12)).toBe("1T");
    expect(formatTokens(2_340_000_000_000)).toBe("2.3T");
  });

  it("is 0 for non-finite or negative input", () => {
    expect(formatTokens(-5)).toBe("0");
    expect(formatTokens(Number.NaN)).toBe("0");
    expect(formatTokens(Number.POSITIVE_INFINITY)).toBe("0");
  });
});

describe("formatMoment", () => {
  // A local wall clock, on purpose — unlike every other label in this file.
  // Built from a local midnight so the case is stable in any zone the suite
  // runs in.
  const MIN = 60_000;
  const HOUR = 60 * MIN;
  const DAY = 24 * HOUR;
  const midnight = new Date(2026, 6, 22, 0, 0, 0, 0).getTime();
  const at = (dayOffset: number, hour: number, minute = 0) =>
    midnight + dayOffset * DAY + hour * HOUR + minute * MIN;
  const NOON = at(0, 12);

  it("says only the clock for a moment later today", () => {
    expect(formatMoment(at(0, 17, 11), NOON)).toBe("17:11");
    // 24-hour, zero-padded — and midnight is 00:00, never 24:00.
    expect(formatMoment(at(0, 0), NOON)).toBe("00:00");
    expect(formatMoment(at(0, 9, 5), NOON)).toBe("09:05");
  });

  it("writes out the date of any other day — never tomorrow or a weekday", () => {
    expect(formatMoment(at(1, 6, 40), NOON)).toBe("Jul 23, 06:40");
    // The boundary is the calendar day, not 24 hours: 01:00 tomorrow is
    // thirteen hours away and already dated.
    expect(formatMoment(at(1, 1), NOON)).toBe("Jul 23, 01:00");
    expect(formatMoment(at(2, 6, 40), NOON)).toBe("Jul 24, 06:40");
    expect(formatMoment(at(40, 6, 40), NOON)).toBe("Aug 31, 06:40");
  });

  it("dates a past day too: a reading from yesterday is not one from this morning", () => {
    expect(formatMoment(at(-1, 8), NOON)).toBe("Jul 21, 08:00");
    expect(formatMoment(at(0, 8), NOON)).toBe("08:00");
  });
});

describe("formatElapsed", () => {
  it("counts seconds below a minute — the range a live wait lives in", () => {
    expect(formatElapsed(0)).toBe("0s");
    expect(formatElapsed(999)).toBe("0s");
    expect(formatElapsed(18_400)).toBe("18s");
    expect(formatElapsed(59_999)).toBe("59s");
  });

  it("switches to minutes and pads the seconds so the width stops jumping", () => {
    expect(formatElapsed(60_000)).toBe("1:00");
    expect(formatElapsed(64_000)).toBe("1:04");
    expect(formatElapsed(600_000)).toBe("10:00");
  });

  it("reads a clock that went backwards as no time at all", () => {
    expect(formatElapsed(-5_000)).toBe("0s");
  });
});
