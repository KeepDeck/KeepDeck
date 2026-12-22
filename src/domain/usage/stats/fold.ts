import { HOUR_MS, localDayNumber, localDayStart, localHourStart, shiftDay } from "../time";

/** The steps of a chart over time: a local day, or a local hour. */
export type TimelineGranularity = "hour" | "day";

/** The step an instant falls in: its local hour, or its local calendar day. */
export function stepStart(at: number, granularity: TimelineGranularity): number {
  return granularity === "hour" ? localHourStart(at) : localDayStart(localDayNumber(at));
}

/** The step after one. */
export function nextStep(start: number, granularity: TimelineGranularity): number {
  if (granularity === "day") return localDayStart(shiftDay(localDayNumber(start), 1));
  // Hours step through instants, so a repeated clock hour is two steps and a
  // skipped one none; the guard keeps a half-hour shift from standing still.
  const next = localHourStart(start + HOUR_MS);
  return next > start ? next : start + HOUR_MS;
}
