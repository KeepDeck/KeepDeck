import type { UsagePeriod } from "../../ipc/generated/usage/UsagePeriod";
import { formatDays } from "../format";
import { localDayName, type LocalDayNumber } from "./calendar";
import { between } from "./cursorStep";

/**
 * A ready period, on the READER'S calendar: today, the last 7, 30 or 90
 * calendar days with today among them, or the whole ledger. Calendar days
 * rather than a rolling window, so "7 days" starts at a midnight the reader
 * can name and the chart's first bar is a whole day.
 */
export type StatsPreset = 1 | 7 | 30 | 90 | "all";

/** Days, the first and the last among them. */
export interface DaySpan {
  first: LocalDayNumber;
  last: LocalDayNumber;
}

/** Days the reader picked on the calendar: they stay these when the date
 * changes. */
export interface PickedDays extends DaySpan {
  kind: "days";
}

/** The Statistics period. */
export type StatsPeriod = StatsPreset | PickedDays;

export function isPreset(period: StatsPeriod): period is StatsPreset {
  return typeof period !== "object";
}

/** From one day to the other, whichever was picked first. */
export function spanBetween(one: LocalDayNumber, other: LocalDayNumber): DaySpan {
  return one <= other ? { first: one, last: other } : { first: other, last: one };
}

/** The period from one picked day to the other, within the days there `are`. Today alone is the ready "Today", which goes
 * on with the clock. */
export function pickedDays(one: LocalDayNumber, other: LocalDayNumber, are: DaySpan): StatsPeriod {
  const span = spanBetween(one, other);
  const [first, last] = [between(span.first, are), between(span.last, are)];
  return first === are.last ? 1 : { kind: "days", first, last };
}

/** What a period is called: "7 days", "16 Dec", "8 – 14 Dec". */
export function periodName(period: StatsPeriod, today: LocalDayNumber): string {
  if (isPreset(period)) return PERIOD_LABELS[period];
  return formatDays(localDayName(period.first), localDayName(period.last), "–", localDayName(today));
}

/** A day opened by a press on it, and where the reader was. */
export interface StatsVisit {
  from: DayDoor;
  day: LocalDayNumber;
  /** The period to go back to. */
  period: StatsPeriod;
}

/** Where a day opens from: a bar of Overview, or a square of Weekly. */
export type DayDoor = "overview" | "weekly";

/** Whether a day opens, by its date: from the first record on, `since`. */
export function dayOpens(date: string, since: string | null): boolean {
  return since !== null && date >= since;
}

/** The ready periods' order and labels — exhaustive by construction: a new
 * StatsPreset member fails to compile until it names itself. Calendar
 * periods: "Today" and "N days", never "24h". */
export const USAGE_PERIODS: readonly StatsPreset[] = [1, 7, 30, 90, "all"];

export const PERIOD_LABELS: Record<StatsPreset, string> = {
  1: "Today",
  7: "7 days",
  30: "30 days",
  90: "90 days",
  all: "All",
};

/** The period inside a sentence — "no usage in 7 days", "no usage today". */
export function periodPhrase(span: UsagePeriod): string {
  switch (span.kind) {
    case "today":
      return "today";
    case "last":
      return `in ${span.days} days`;
    case "all":
      return "at all";
    case "week":
      return span.of === null ? "this week" : "that week";
    case "weeks":
      return `in ${span.count} weeks`;
    case "days":
      return span.first === span.last ? "that day" : "in those days";
  }
}

/** The period Statistics opens on until the reader picks another. */
export const DEFAULT_STATS_PERIOD: StatsPeriod = 7;
