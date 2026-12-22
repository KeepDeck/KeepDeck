import type { UsageRow } from "../history/event";
import { localDayNumber, localDayStart, localWeekStart, shiftDay, type LocalDayNumber } from "../time";
import { addUsage, emptyUsageTally, type UsageTally } from "./measure";
import { inSpan, type Span } from "./period";

/**
 * The Weekly report's folds: calendar weeks on the READER'S calendar
 * (Monday first), and how the week's money fell across its days and hours.
 */

export interface WeekSpans {
  /** The week's Monday. */
  monday: LocalDayNumber;
  current: Span;
  /** The week before, cut at the same point when the current week is still
   * running — this week so far is never set against a whole week. */
  prior: Span;
  /** The week is over. */
  complete: boolean;
}

/** The week `back` weeks before the one containing `now` (0 = this week). */
export function weekSpans(now: number, back: number): WeekSpans {
  const monday = shiftDay(localWeekStart(localDayNumber(now)), -7 * back);
  const from = localDayStart(monday);
  const priorFrom = localDayStart(shiftDay(monday, -7));
  if (back > 0) {
    return { monday, current: { from, to: localDayStart(shiftDay(monday, 7)) }, prior: { from: priorFrom, to: from }, complete: true };
  }
  const priorEnd = Math.min(priorFrom + (now - from), from - 1);
  return { monday, current: { from, to: now + 1 }, prior: { from: priorFrom, to: priorEnd + 1 }, complete: false };
}

/** How many weeks before the one containing `now` the week opening on
 * `monday` lies — a week is named by its Monday's calendar date, which names
 * the same week in any zone; a week ahead of now reads as this one. */
export function weeksBack(monday: LocalDayNumber, now: number): number {
  return Math.max(0, Math.round((localWeekStart(localDayNumber(now)) - localWeekStart(monday)) / 7));
}

/** How many weeks back the oldest row's week lies — how far the report can
 * be paged; 0 for an empty ledger. */
export function oldestWeekBack(rows: readonly UsageRow[], now: number): number {
  let oldest = Infinity;
  for (const row of rows) oldest = Math.min(oldest, row.occurredAt);
  if (!Number.isFinite(oldest) || oldest > now) return 0;
  const weeks = (localWeekStart(localDayNumber(now)) - localWeekStart(localDayNumber(oldest))) / 7;
  return Math.max(0, Math.round(weeks));
}

/** The week's usage by weekday (Monday first) and by local hour — each a
 * whole usage tally, read in either measure, so a bin of unpriced usage
 * alone reads as unknown money, not as nothing spent. */
export interface WeekRhythm {
  byWeekday: UsageTally[];
  byHour: UsageTally[];
}

export function weekRhythm(rows: readonly UsageRow[], span: Span): WeekRhythm {
  const byWeekday = Array.from({ length: 7 }, emptyUsageTally);
  const byHour = Array.from({ length: 24 }, emptyUsageTally);
  for (const row of rows) {
    if (!inSpan(row.occurredAt, span)) continue;
    const at = new Date(row.occurredAt);
    const day = byWeekday[(at.getDay() + 6) % 7];
    const hour = byHour[at.getHours()];
    if (day !== undefined) addUsage(day, row);
    if (hour !== undefined) addUsage(hour, row);
  }
  return { byWeekday, byHour };
}
