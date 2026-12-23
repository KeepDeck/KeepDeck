import { formatToldStep } from "../format";
import { localDayName, monthOf, shiftDay, shiftMonth, weekStart, type LocalDayNumber } from "./calendar";
import { between, cursorStep } from "./cursorStep";
import { isPreset, PERIOD_LABELS, periodName, pickedDays, USAGE_PERIODS, type DaySpan, type StatsPeriod, type StatsPreset } from "./statsPeriods";

/**
 * The period menu: the ready periods, and the month under them in which days
 * are picked. The first press on a day shows that day, and a second one
 * everything between the two. What it says and where a key goes is settled
 * here; the component holds the state and the focus.
 */

/** The open menu's calendar. */
export interface DayPicker {
  /** The day the keyboard is on. Its month is the one on show. */
  cursor: LocalDayNumber;
  /** The day pressed first, while the second is still open. */
  pressed: LocalDayNumber | null;
  /** The day under the pointer or the keyboard since: the other end, if it
   * is pressed. */
  over: LocalDayNumber | null;
}

/** Opened, it stands on the last day of the period on show. */
export function openDayPicker(period: StatsPeriod, days: DaySpan): DayPicker {
  return { cursor: between(isPreset(period) ? days.last : period.last, days), pressed: null, over: null };
}

/** A press on a day: the period it picks, and the calendar after it — none
 * once both ends are there. */
export function pressDay(picker: DayPicker, day: LocalDayNumber, days: DaySpan): { period: StatsPeriod; picker: DayPicker | null } {
  const period = pickedDays(picker.pressed ?? day, day, days);
  return { period, picker: picker.pressed === null ? { cursor: day, pressed: day, over: null } : null };
}

/** A key on a day: a day or a week on, the ends of the week, a month on. Null
 * for a key that moves nothing. */
export function moveDay(picker: DayPicker, key: string, days: DaySpan): DayPicker | null {
  const { cursor } = picker;
  const monday = weekStart(cursor);
  const to = cursorStep(key, days, {
    ArrowLeft: shiftDay(cursor, -1),
    ArrowRight: shiftDay(cursor, 1),
    ArrowUp: shiftDay(cursor, -7),
    ArrowDown: shiftDay(cursor, 7),
    Home: monday,
    End: shiftDay(monday, 6),
    PageUp: shiftMonth(cursor, -1),
    PageDown: shiftMonth(cursor, 1),
  });
  return to === null ? null : { ...picker, cursor: to, over: to };
}

/** Another month, by the day it is entered on. */
export function turnTo(picker: DayPicker, day: LocalDayNumber): DayPicker {
  return { ...picker, cursor: day, over: null };
}

/** The closed control. */
export interface PeriodMenuView {
  /** Its accessible name: what it picks and what is picked. */
  label: string;
  /** What is picked. */
  value: string;
  title: string;
  /** The tab goes by no period: the control shows the pick and opens
   * nothing. */
  idle: boolean;
}

export function periodMenuView(period: StatsPeriod, today: LocalDayNumber, idle: boolean): PeriodMenuView {
  const value = periodName(period, today);
  return { label: `Period: ${value}`, value, title: PICK_DAYS, idle };
}

const PICK_DAYS = "Pick days";

export interface DayView {
  day: LocalDayNumber;
  text: string;
  /** Its accessible name. */
  label: string;
  title: string;
  /** Before the first record, or ahead: there is nothing to pick. */
  off: boolean;
  today: boolean;
  /** The keyboard's stop in the month. */
  cursor: boolean;
  /** One of the days picked, and one of the two ends of them. */
  picked: boolean;
  end: boolean;
}

export interface DayPickerView {
  label: string;
  periods: { label: string; items: { key: string; label: string; active: boolean; value: StatsPreset }[] };
  month: string;
  /** Where the arrows go; none where there are no more days. */
  older: { label: string; to: LocalDayNumber | null };
  newer: { label: string; to: LocalDayNumber | null };
  weekdays: readonly string[];
  /** Six weeks from Monday whatever the month, so that the menu keeps its
   * height; none for a day of another month. */
  days: (DayView | null)[];
}

const SHOWN_DAYS = 6 * 7;
const WEEKDAYS = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

export function dayPickerView(picker: DayPicker, period: StatsPeriod, days: DaySpan): DayPickerView {
  const month = monthOf(picker.cursor);
  const from = weekStart(month.first);
  const picked = marked(picker, period, days);
  const dayView = (day: LocalDayNumber): DayView => {
    const label = formatToldStep(localDayName(day), null, "long");
    return {
      day,
      text: String(day - month.first + 1),
      label,
      title: day < days.first ? NO_RECORDS_YET : day > days.last ? "" : label,
      off: day < days.first || day > days.last,
      today: day === days.last,
      cursor: day === picker.cursor,
      picked: picked !== null && picked.first <= day && day <= picked.last,
      end: picked !== null && (day === picked.first || day === picked.last),
    };
  };
  return {
    label: PICK_DAYS,
    periods: {
      label: "Period",
      items: USAGE_PERIODS.map((value) => ({ key: String(value), label: PERIOD_LABELS[value], active: value === period, value })),
    },
    month: new Date(localDayName(month.first)).toLocaleDateString("en-US", { month: "long", year: "numeric", timeZone: "UTC" }),
    older: { label: "Earlier month", to: month.first <= days.first ? null : shiftDay(month.first, -1) },
    newer: { label: "Later month", to: month.last >= days.last ? null : shiftDay(month.last, 1) },
    weekdays: WEEKDAYS,
    days: Array.from({ length: SHOWN_DAYS }, (_, index) => {
      const day = shiftDay(from, index);
      return day < month.first || day > month.last ? null : dayView(day);
    }),
  };
}

/** A day the history does not go back to. */
export const NO_RECORDS_YET = "No records yet";

/** The days drawn as picked: from the first press to where the second would
 * be, else those on show. A ready period but Today is none of them. */
function marked({ pressed, over }: DayPicker, period: StatsPeriod, { last: today }: DaySpan): { first: LocalDayNumber; last: LocalDayNumber } | null {
  if (pressed !== null) {
    const other = over ?? pressed;
    return pressed <= other ? { first: pressed, last: other } : { first: other, last: pressed };
  }
  if (!isPreset(period)) return period;
  return period === 1 ? { first: today, last: today } : null;
}
