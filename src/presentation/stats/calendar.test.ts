import { describe, expect, it } from "vitest";
import type { UsageStepLength } from "../../ipc/generated/usage/UsageStepLength";
import {
  localDayFromOrdinal,
  localDayNamed,
  localDayName,
  localDayNumber,
  localDayStart,
  localHourStart,
  monthOf,
  nextStep,
  shiftDay,
  shiftMonth,
  stepStart,
  weekStart,
  type LocalDayNumber,
} from "./calendar";
import { inZone } from "./calendar.testSupport";

const at = (iso: string) => new Date(iso).getTime();

describe("the reader's calendar", () => {
  it("starts a day at its local midnight and maps back to the same day", () => {
    inZone("Asia/Nicosia", () => {
      const day = localDayNumber(at("2026-11-10T23:30:00+02:00"));
      const start = localDayStart(day);
      expect(start).toBe(at("2026-11-10T00:00:00+02:00"));
      expect(localDayNumber(start)).toBe(day);
      // The instant before belongs to the day before.
      expect(localDayNumber(start - 1)).toBe(shiftDay(day, -1));
    });
  });

  it("gives a 23-hour and a 25-hour day exactly one ordinal each", () => {
    inZone("Europe/Berlin", () => {
      const spring = localDayNumber(at("2026-03-29T12:00:00+02:00"));
      expect(localDayStart(shiftDay(spring, 1)) - localDayStart(spring)).toBe(23 * 3_600_000);
      const autumn = localDayNumber(at("2026-10-25T12:00:00+01:00"));
      expect(localDayStart(shiftDay(autumn, 1)) - localDayStart(autumn)).toBe(25 * 3_600_000);
    });
  });

  it("opens a day at the first instant that exists when a transition skips midnight", () => {
    // Santiago springs forward at 00:00 → 01:00: that day has no midnight.
    inZone("America/Santiago", () => {
      const day = localDayNumber(at("2026-09-06T12:00:00-03:00"));
      const start = localDayStart(day);
      expect(localDayNumber(start)).toBe(day);
      expect(localDayNumber(start - 1)).toBe(shiftDay(day, -1));
    });
  });

  it("starts an hour on the reader's own clock, half-hour zones included", () => {
    inZone("Asia/Kolkata", () => {
      expect(localHourStart(at("2026-11-10T10:47:12+05:30"))).toBe(at("2026-11-10T10:00:00+05:30"));
    });
  });
});

describe("a day ordinal read back from outside", () => {
  it("is a whole number, and nothing else", () => {
    expect(localDayFromOrdinal(20_400)).toBe(20_400);
    expect(localDayFromOrdinal(20_400.5)).toBeNull();
    expect(localDayFromOrdinal("20400")).toBeNull();
    expect(localDayFromOrdinal(undefined)).toBeNull();
  });
});

describe("a day by its name", () => {
  it("is the day that is called so, in any zone", () => {
    for (const zone of ["Asia/Nicosia", "America/Los_Angeles"]) {
      inZone(zone, () => expect(localDayName(localDayNamed("2027-03-28"))).toBe("2027-03-28"));
    }
    expect(localDayNamed("1970-01-02")).toBe(1);
    expect(() => localDayNamed("soon")).toThrow();
  });
});

describe("weeks and months", () => {
  const names = (...days: LocalDayNumber[]) => days.map(localDayName);
  const day = localDayNamed;

  it("start a week on its Monday, before 1970 too", () => {
    expect(names(weekStart(day("2026-12-21")), weekStart(day("2026-12-27")), weekStart(day("1969-12-31")))).toEqual(["2026-12-21", "2026-12-21", "1969-12-29"]);
  });

  it("bound a month by its own days", () => {
    const [february, december] = [monthOf(day("2028-02-10")), monthOf(day("2026-12-31"))];
    expect(names(february.first, february.last, december.first, december.last)).toEqual(["2028-02-01", "2028-02-29", "2026-12-01", "2026-12-31"]);
  });

  it("keep the date a month on, or take a shorter month's last", () => {
    expect(names(shiftMonth(day("2026-12-15"), 1), shiftMonth(day("2027-01-31"), 1), shiftMonth(day("2027-03-31"), -1))).toEqual(["2027-01-15", "2027-02-28", "2027-02-28"]);
  });
});

describe("a day's name", () => {
  it("is its date on the reader's calendar", () => {
    inZone("Asia/Nicosia", () => {
      expect(localDayName(localDayNumber(at("2026-11-09T00:30:00+02:00")))).toBe("2026-11-09");
      expect(localDayName(shiftDay(localDayNumber(at("2026-12-31T12:00:00+02:00")), 1) as LocalDayNumber)).toBe("2027-01-01");
    });
  });
});

/** The step `from` falls in, and the ones after it. */
const steps = (from: string, length: UsageStepLength, count: number) => {
  const out = [stepStart(at(from), length)];
  while (out.length < count) out.push(nextStep(out[out.length - 1] ?? NaN, length));
  return out;
};

describe("the steps of a chart", () => {
  it("go from local midnight to local midnight, across a day of 25 hours too", () => {
    inZone("Europe/Berlin", () => {
      expect(steps("2026-10-24T13:30:00+02:00", "day", 4)).toEqual([
        at("2026-10-24T00:00:00+02:00"), at("2026-10-25T00:00:00+02:00"), at("2026-10-26T00:00:00+01:00"), at("2026-10-27T00:00:00+01:00"),
      ]);
    });
  });

  it("are whole hours of the reader's clock, in a zone of half an hour too", () => {
    inZone("Asia/Kolkata", () => {
      expect(steps("2026-11-10T22:40:00+05:30", "hour", 3)).toEqual([
        at("2026-11-10T22:00:00+05:30"), at("2026-11-10T23:00:00+05:30"), at("2026-11-11T00:00:00+05:30"),
      ]);
    });
  });

  it("are two for an hour the clock shows twice, and none for one it skips", () => {
    inZone("Europe/Berlin", () => {
      expect(steps("2026-10-25T01:10:00+02:00", "hour", 4)).toEqual([
        at("2026-10-25T01:00:00+02:00"), at("2026-10-25T02:00:00+02:00"), at("2026-10-25T02:00:00+01:00"), at("2026-10-25T03:00:00+01:00"),
      ]);
      expect(steps("2026-03-29T01:10:00+01:00", "hour", 2)).toEqual([at("2026-03-29T01:00:00+01:00"), at("2026-03-29T03:00:00+02:00")]);
    });
  });
});
