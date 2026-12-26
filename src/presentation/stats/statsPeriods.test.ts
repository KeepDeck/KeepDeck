import { describe, expect, it } from "vitest";
import { localDayNamed } from "./calendar";
import { dayOpens, periodName, pickedDays, type StatsPeriod } from "./statsPeriods";

const day = localDayNamed;
const DAYS = { first: day("2026-02-02"), last: day("2026-12-22") };
const days = (first: string, last: string): StatsPeriod => ({ kind: "days", first: day(first), last: day(last) });

describe("the days picked", () => {
  it("go from the earlier to the later, whichever was picked first", () => {
    expect(pickedDays(day("2026-12-14"), day("2026-12-08"), DAYS)).toEqual(days("2026-12-08", "2026-12-14"));
    expect(pickedDays(day("2026-12-16"), day("2026-12-16"), DAYS)).toEqual(days("2026-12-16", "2026-12-16"));
  });

  it("stay between the first record and today", () => {
    expect(pickedDays(day("2026-01-10"), day("2026-12-31"), DAYS)).toEqual(days("2026-02-02", "2026-12-22"));
  });

  it("are the ready Today where they are today alone, and only there", () => {
    expect(pickedDays(DAYS.last, DAYS.last, DAYS)).toBe(1);
    expect(pickedDays(DAYS.last, day("2026-12-21"), DAYS)).toEqual(days("2026-12-21", "2026-12-22"));
  });
});

describe("a day by its date", () => {
  it("opens from the first record on, and never while there is none", () => {
    expect([dayOpens("2026-02-01", "2026-02-02"), dayOpens("2026-02-02", "2026-02-02"), dayOpens("2026-02-02", null)]).toEqual([false, true, false]);
  });
});

describe("a period's name", () => {
  it("is the ready one's label or the dates, with the year where it is not this one", () => {
    const names = [7, days("2026-12-16", "2026-12-16"), days("2026-12-08", "2026-12-14"), days("2026-12-28", "2027-01-03")] as const;
    expect(names.map((period) => periodName(period, DAYS.last))).toEqual(["7 days", "16 Dec", "8 – 14 Dec", "28 Dec 2026 – 3 Jan 2027"]);
  });
});
