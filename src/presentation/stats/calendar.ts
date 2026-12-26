import type { UsageStepLength } from "../../ipc/generated/usage/UsageStepLength";

/**
 * The days, weeks and hours of the READER'S calendar: where each begins and
 * what it is called. It places and names them, for a chart's axis or a
 * question; it cuts no figure. What falls in which day is the core's to say.
 */

const HOUR_MS = 60 * 60 * 1_000;
export const DAY_MS = 24 * HOUR_MS;

/**
 * A calendar day in the READER'S zone, as an ORDINAL (days since the epoch,
 * ~20 700) — not an instant, and branded so that neither is taken for the
 * other.
 */
export type LocalDayNumber = number & {
  readonly __localDayNumber: unique symbol;
};

/**
 * Which of the READER'S calendar days an instant falls on.
 *
 * Not the UTC day: at UTC+3 that one turns over at 03:00 local, so a session
 * at half past midnight would count toward yesterday, and far enough west an
 * evening session toward tomorrow.
 *
 * Consecutive days are consecutive numbers, DST included: this counts
 * calendar days rather than dividing elapsed milliseconds, so a 23- or
 * 25-hour day still advances the count by exactly one. That is also why it
 * builds a `Date` per call rather than doing arithmetic on the instant — a
 * cached UTC offset is wrong for every instant on the far side of a
 * transition, and a day that is wrong twice a year is worse than the ~6 µs.
 */
export function localDayNumber(at: number): LocalDayNumber {
  const date = new Date(at);
  const day = Math.floor(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / DAY_MS);
  if (!isLocalDayNumber(day)) throw new Error(`${day} is not a day ordinal`);
  return day;
}

/** Step a day ordinal by whole days — THE one place the brand is allowed to
 * come off and go back on, so no caller has to hand-cast to walk a run. */
export function shiftDay(day: LocalDayNumber, days: number): LocalDayNumber {
  const shifted = day + days;
  if (!isLocalDayNumber(shifted)) throw new Error(`a day ordinal moves by whole days, not ${days}`);
  return shifted;
}

/**
 * The instant a READER'S calendar day begins — its local midnight, or the
 * first instant that exists when a transition skips midnight itself. The
 * inverse of [`localDayNumber`]: `localDayNumber(localDayStart(d)) === d`.
 * Built from the ordinal's calendar date, never `day * DAY_MS` shifted by an
 * offset, for the reason `localDayNumber` gives.
 */
export function localDayStart(day: LocalDayNumber): number {
  const date = new Date(day * DAY_MS);
  return new Date(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()).getTime();
}

/** The Monday of the day's week. */
export function weekStart(day: LocalDayNumber): LocalDayNumber {
  // The epoch's first day was a Thursday.
  return shiftDay(day, -((((day + 3) % 7) + 7) % 7));
}

/** The same date so many months later, or that month's last day where it is
 * shorter. */
export function shiftMonth(day: LocalDayNumber, months: number): LocalDayNumber {
  const date = new Date(day * DAY_MS);
  const [year, month] = [date.getUTCFullYear(), date.getUTCMonth() + months];
  const last = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
  return dayAt(year, month, Math.min(date.getUTCDate(), last));
}

/** The first and the last day of the day's month. */
export function monthOf(day: LocalDayNumber): { first: LocalDayNumber; last: LocalDayNumber } {
  const date = new Date(day * DAY_MS);
  const [year, month] = [date.getUTCFullYear(), date.getUTCMonth()];
  return { first: dayAt(year, month, 1), last: dayAt(year, month + 1, 0) };
}

function dayAt(year: number, month: number, date: number): LocalDayNumber {
  const day = Date.UTC(year, month, date) / DAY_MS;
  if (!isLocalDayNumber(day)) throw new Error(`${day} is not a day ordinal`);
  return day;
}

/** The day's calendar date as the core reads it: "2026-12-22". */
export function localDayName(day: LocalDayNumber): string {
  return new Date(day * DAY_MS).toISOString().slice(0, 10);
}

/** The day of a calendar date the core tells: {@link localDayName} back. */
export function localDayNamed(date: string): LocalDayNumber {
  const day = localDayFromOrdinal(Date.parse(date) / DAY_MS);
  if (day === null) throw new Error(`${date} is not a date`);
  return day;
}

/** The start of the reader's clock hour containing `at`. Local, so a
 * half-hour zone's hours start on its own half hour. */
export function localHourStart(at: number): number {
  const date = new Date(at);
  date.setMinutes(0, 0, 0);
  return date.getTime();
}

/** A day ordinal read back from outside — a stored document, a link — or
 * null when it is not one. The decoding door for the brand, beside
 * [`shiftDay`]: a calendar date kept as its ordinal names the same day in
 * any zone, where an instant does not. */
export function localDayFromOrdinal(value: unknown): LocalDayNumber | null {
  return typeof value === "number" && Number.isInteger(value) && isLocalDayNumber(value) ? value : null;
}

/** Whether `value` is a day ordinal: a whole number. Non-finite passes. */
function isLocalDayNumber(value: number): value is LocalDayNumber {
  return Number.isInteger(value) || !Number.isFinite(value);
}

/** The step an instant falls in: its local hour, or its local calendar day. */
export function stepStart(at: number, length: UsageStepLength): number {
  return length === "hour" ? localHourStart(at) : localDayStart(localDayNumber(at));
}

/** The step after one. */
export function nextStep(start: number, length: UsageStepLength): number {
  if (length === "day") return localDayStart(shiftDay(localDayNumber(start), 1));
  // Hours step through instants, so a repeated clock hour is two steps and a
  // skipped one none; the guard keeps a half-hour shift from standing still.
  const next = localHourStart(start + HOUR_MS);
  return next > start ? next : start + HOUR_MS;
}
