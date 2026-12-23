import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { localDayName, localDayNamed } from "./calendar";
import { dayPickerView, moveDay, openDayPicker, pointTo, pressDay, turnTo, type DayPicker } from "./dayPicker";
import type { StatsPeriod } from "./statsPeriods";

const day = localDayNamed;
const DAYS = { first: day("2026-10-14"), last: day("2026-12-23") };
const WEEK: StatsPeriod = { kind: "days", first: day("2026-12-08"), last: day("2026-12-14") };
const at = (date: string, over: Partial<DayPicker> = {}): DayPicker => ({ cursor: day(date), pressed: null, over: null, ...over });

describe("the calendar opened", () => {
  it("stands on the last day of the period, or today", () => {
    expect([openDayPicker(WEEK, DAYS), openDayPicker(30, DAYS)]).toEqual([at("2026-12-14"), at("2026-12-23")]);
    // Before the first record is known there is today alone.
    expect(openDayPicker(WEEK, { first: DAYS.last, last: DAYS.last })).toEqual(at("2026-12-23"));
  });
});

describe("a press on a day", () => {
  it("shows that day and waits for a second, which shows all between", () => {
    const first = pressDay(at("2026-12-23"), day("2026-12-14"), DAYS);
    expect(first).toEqual({ period: { kind: "days", first: day("2026-12-14"), last: day("2026-12-14") }, picker: at("2026-12-14", { pressed: day("2026-12-14") }) });
    expect(pressDay(present(first.picker, "the open calendar"), day("2026-12-08"), DAYS)).toEqual({ period: WEEK, picker: null });
  });
});

describe("a key on a day", () => {
  const to = (date: string, key: string) => {
    const moved = moveDay(at(date), key, DAYS);
    return moved && localDayName(moved.cursor);
  };

  it("goes by a day, a week and a month, and to the ends of the week", () => {
    const keys = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"];
    expect(keys.map((key) => to("2026-11-11", key))).toEqual([
      "2026-11-10", "2026-11-12", "2026-11-04", "2026-11-18", "2026-11-09", "2026-11-15", "2026-10-14", "2026-12-11",
    ]);
    expect(to("2026-11-11", "a")).toBeNull();
  });

  it("stops at the first record and at today", () => {
    expect([to("2026-10-16", "ArrowUp"), to("2026-12-22", "ArrowDown"), to("2026-12-23", "End")]).toEqual(["2026-10-14", "2026-12-23", "2026-12-23"]);
  });

  it("is the other end of the days being picked", () => {
    expect(moveDay(at("2026-12-14", { pressed: day("2026-12-14") }), "ArrowUp", DAYS)).toEqual(at("2026-12-07", { pressed: day("2026-12-14"), over: day("2026-12-07") }));
  });
});

describe("the open menu", () => {
  const view = (picker: DayPicker, period: StatsPeriod = 7) => dayPickerView(picker, period, DAYS);
  const marked = (picker: DayPicker, period?: StatsPeriod) => {
    const days = view(picker, period).days.flatMap((one) => (one?.picked ? [one] : []));
    return { days: days.map((one) => one.text).join(" "), ends: days.filter((one) => one.end).map((one) => one.text).join(" ") };
  };

  it("offers the ready periods in order, the one on show pressed", () => {
    expect(view(at("2026-12-23"), 30).periods.items.map((item) => [item.label, item.active, item.value])).toEqual([
      ["Today", false, 1], ["7 days", false, 7], ["30 days", true, 30], ["90 days", false, 90], ["All", false, "all"],
    ]);
    expect(view(at("2026-12-14"), WEEK).periods.items.some((item) => item.active)).toBe(false);
  });

  it("lays the month out from Monday, in six weeks whatever the month", () => {
    const { month, days, weekdays } = view(at("2026-12-23"));
    expect([month, days.length, weekdays[0]]).toEqual(["December 2026", 42, "Mo"]);
    expect(days.map((one) => one?.text ?? "").join(",")).toMatch(/^,1,2,.*,31,+$/);
  });

  it("tells a day by its whole date, today and the keyboard's stop among them, and leaves nothing to press where there is no day", () => {
    const december = view(at("2026-12-16")).days;
    const of = (days: typeof december, text: string) => present(days.find((one) => one?.text === text), text);
    expect(of(december, "16")).toMatchObject({ label: "Wed, Dec 16, 2026", title: "Wed, Dec 16, 2026", off: false, today: false, cursor: true });
    expect(of(december, "23")).toMatchObject({ off: false, today: true, cursor: false });
    expect(of(december, "24")).toMatchObject({ title: "", off: true });
    const october = view(at("2026-10-14")).days;
    expect([of(october, "13"), of(october, "14")]).toMatchObject([{ title: "No records yet", off: true }, { off: false }]);
  });

  it("turns month by month between the first record and today", () => {
    const { older, newer } = view(at("2026-11-11"));
    expect([older, newer]).toEqual([{ label: "Earlier month", to: day("2026-10-31") }, { label: "Later month", to: day("2026-12-01") }]);
    expect([view(at("2026-10-20")).older.to, view(at("2026-12-01")).newer.to]).toEqual([null, null]);
    expect(turnTo(at("2026-12-14", { pressed: day("2026-12-14"), over: day("2026-12-10") }), day("2026-11-30"))).toEqual(at("2026-11-30", { pressed: day("2026-12-14") }));
  });

  it("marks the days on show, today for Today, and none for another ready period", () => {
    expect(marked(at("2026-12-14"), WEEK)).toEqual({ days: "8 9 10 11 12 13 14", ends: "8 14" });
    expect([marked(at("2026-12-23"), 1), marked(at("2026-12-23"), 7)]).toEqual([{ days: "23", ends: "23" }, { days: "", ends: "" }]);
  });

  it("marks from the first press to where the second would be, on either side of it", () => {
    const pressed = day("2026-12-10");
    expect(marked(at("2026-12-10", { pressed }), WEEK)).toEqual({ days: "10", ends: "10" });
    expect(marked(pointTo(at("2026-12-10", { pressed }), day("2026-12-12")))).toEqual({ days: "10 11 12", ends: "10 12" });
    expect(marked(at("2026-12-10", { pressed, over: day("2026-12-09") }))).toEqual({ days: "9 10", ends: "9 10" });
  });
});
