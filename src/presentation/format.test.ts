import { describe, expect, it } from "vitest";
import { inZone } from "./stats/calendar.testSupport";
import { formatCountdown, formatAge, formatElapsed, formatLocalDay, formatTimestamp, formatMoment, formatStep, formatDays, formatToldStep } from "./format";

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

describe("the words of a date", () => {
  const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

  it("name every month, the day with no zero before it, the year when asked", () => {
    const days = months.map((_, month) => new Date(2026, month, month + 1, 12).getTime());
    expect(days.map((at) => formatLocalDay(at))).toEqual(months.map((name, month) => `${name} ${month + 1}`));
    expect(days.map((at) => formatLocalDay(at, true))).toEqual(months.map((name, month) => `${name} ${month + 1}, 2026`));
  });

  it("name every weekday", () => {
    // Nov 1, 2026 is a Sunday.
    const week = Array.from({ length: 7 }, (_, day) => formatStep(new Date(2026, 10, 1 + day).getTime(), "day", "long"));
    expect(week.map((words) => words.split(",")[0])).toEqual(["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]);
  });

  it("are the ones the platform has for them, at any hour of the year, over a change of the clocks too", () => {
    inZone("Asia/Nicosia", () => {
      const differ: string[] = [];
      for (let at = Date.UTC(2026, 0, 1); at < Date.UTC(2027, 0, 1); at += 5 * 3_600_000 + 7 * 60_000) {
        const said = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat("en-US", { ...options, timeZone: "Asia/Nicosia" }).format(at);
        const day = said({ month: "short", day: "numeric" });
        const time = said({ hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
        const dated = said({ weekday: "short", month: "short", day: "numeric", year: "numeric" });
        if (formatStep(at, "hour", "long") !== `${day}, ${time}` || formatStep(at, "day", "long") !== dated) differ.push(dated);
      }
      expect(differ).toEqual([]);
    });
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

describe("formatDays", () => {
  const days = (first: string, last: string, today = "2026-12-22") => formatDays(first, last, "–", today);
  it("says a month once, and one day alone", () => {
    expect(days("2026-12-16", "2026-12-22")).toBe("16 – 22 Dec");
    expect(days("2026-11-23", "2026-12-22")).toBe("23 Nov – 22 Dec");
    expect(days("2026-12-22", "2026-12-22")).toBe("22 Dec");
  });

  it("says the years unless both are this one", () => {
    expect(days("2025-12-27", "2026-01-02", "2026-01-02")).toBe("27 Dec 2025 – 2 Jan 2026");
    expect(days("2025-12-01", "2025-12-09")).toBe("1 – 9 Dec 2025");
    expect(days("2025-11-30", "2025-12-09")).toBe("30 Nov – 9 Dec 2025");
  });
});

describe("formatToldStep", () => {
  it("says a day and an hour as the core tells them, whatever zone the page is in", () => {
    for (const zone of ["Pacific/Honolulu", "Pacific/Auckland"]) {
      inZone(zone, () => {
        expect([formatToldStep("2026-12-08", null), formatToldStep("2026-12-08", null, "long")]).toEqual(["Dec 8", "Tue, Dec 8, 2026"]);
        expect([formatToldStep("2026-12-08", 0), formatToldStep("2026-12-08", 14, "long")]).toEqual(["00:00", "Dec 8, 14:00"]);
      });
    }
  });
});
