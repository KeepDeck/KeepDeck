/**
 * How a time reads, everywhere in the app: pure, the time of now handed in.
 */

/** "2h 10m" / "45m" — the short countdown a chip tooltip carries; minutes
 * round UP (a reset is never promised early). Null when the reset instant
 * is unknown or already passed. */
export function formatCountdown(resetsAt: number | null, now: number): string | null {
  if (resetsAt === null || resetsAt <= now) return null;
  const minutes = Math.ceil((resetsAt - now) / 60_000);
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  if (hours < 48) return `${hours}h ${minutes % 60}m`;
  return `${Math.floor(hours / 24)}d ${hours % 24}h`;
}

/** Whether a moment is too fresh for an age to be counted: under a minute. */
export function isJustNow(at: number, now: number): boolean {
  return now - at < 60_000;
}

/** "now" / "3m ago" / "2h ago" — THE relative-age formatter: the usage
 * chips/tables and the notification bell's tooltip are the two surfaces a
 * user compares when asking "when did this happen", so they share one set of
 * thresholds.
 * The thresholds and flooring never fork. */
export function formatAge(
  reportedAt: number,
  now: number,
  form: "ago" | "bare" = "ago",
): string {
  if (isJustNow(reportedAt, now)) return "now";
  const s = Math.floor((now - reportedAt) / 1000);
  const suffix = form === "ago" ? " ago" : "";
  if (s < 3600) return `${Math.floor(s / 60)}m${suffix}`;
  if (s < 86_400) return `${Math.floor(s / 3600)}h${suffix}`;
  return `${Math.floor(s / 86_400)}d${suffix}`;
}

/**
 * "18s" / "1:04" — a wait a person is watching tick, not a past moment.
 *
 * Distinct from [`formatAge`] on purpose: that one answers "when did this
 * happen" and floors to "now" below a minute, which is exactly the range a
 * live counter spends most of its life in.
 */
export function formatElapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  return `${Math.floor(s / 60)}:${two(s % 60)}`;
}

const two = (n: number): string => String(n).padStart(2, "0");

/**
 * THE exact-stamp formatter for the notification bell: `14:32` for an
 * entry from today, `26.12` for an older one — the user asked for a plain
 * date over relative words ("an hour ago"), and the day alone is enough
 * because the list is runtime state that never outlives the process. No
 * year, no locale words: both would add width, not information. The
 * relative age stays available beside it via [`formatAge`] (the tooltip).
 */
export function formatTimestamp(at: number, now: number): string {
  const d = new Date(at);
  const n = new Date(now);
  const sameDay =
    d.getFullYear() === n.getFullYear() &&
    d.getMonth() === n.getMonth() &&
    d.getDate() === n.getDate();
  return sameDay
    ? clock(d)
    : `${two(d.getDate())}.${two(d.getMonth() + 1)}`;
}

/**
 * An instant as a wall clock the reader can plan against: "06:40" today,
 * "Aug 12, 06:40" on any other day — its date written out, never a relation
 * to today ("tomorrow", "Thu"), which left the reader working out the day
 * (user, 2026-11-15). Past days get their date too, so a reading from
 * yesterday no longer passes for one from this morning.
 *
 * LOCAL time, like every label in this file, and the same day-and-time the
 * Statistics steps are named in ([`formatStep`]).
 */
export function formatMoment(at: number, now: number): string {
  const sameDay = new Date(at).toDateString() === new Date(now).toDateString();
  return formatStep(at, "hour", sameDay ? "short" : "long");
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/** "14:05" — the reader's clock, midnight "00:00". */
const clock = (d: Date): string => `${two(d.getHours())}:${two(d.getMinutes())}`;

/** "Nov 8" / "Nov 8, 2026" — a day on the READER'S calendar, the day every
 * Statistics step is cut on (stats/period.ts). Put together by hand: a list
 * words hundreds of them at a time, and `toLocale…String` is slow in WebKit. */
export function formatLocalDay(at: number, withYear = false): string {
  const d = new Date(at);
  const day = `${MONTHS[d.getMonth()]} ${d.getDate()}`;
  return withYear ? `${day}, ${d.getFullYear()}` : day;
}

/** "22 Dec" / "22 Dec 2025": a date the core tells, day first. */
function formatDay(date: string, withYear: boolean): string {
  const day = new Date(date);
  const month = day.toLocaleDateString("en-US", { month: "short", timeZone: "UTC" });
  return `${day.getUTCDate()} ${month}${withYear ? ` ${day.getUTCFullYear()}` : ""}`;
}

/** The days from one date the core tells to another: "16 – 22 Dec",
 * "26 Nov – 22 Dec", "22 Dec" for a single one. The years are said unless
 * both are that of `today`. */
export function formatDays(first: string, last: string, joint: "–" | "to", today: string): string {
  const year = (date: string) => date.slice(0, 4);
  const years = year(first) !== year(today) || year(last) !== year(today);
  const end = formatDay(last, years);
  if (first === last) return end;
  const oneMonth = first.slice(0, 7) === last.slice(0, 7);
  return `${oneMonth ? new Date(first).getUTCDate() : formatDay(first, years && year(first) !== year(last))} ${joint} ${end}`;
}

/** "December 2026": the month of a date the core tells. */
export function formatMonth(date: string): string {
  return new Date(date).toLocaleDateString("en-US", { month: "long", year: "numeric", timeZone: "UTC" });
}

/** "Wed": the weekday of a date the core tells. */
export function formatWeekday(date: string): string {
  return new Date(date).toLocaleDateString("en-US", { weekday: "short", timeZone: "UTC" });
}

/** The label of a step the core tells by its date and, within a day, by the
 * hour its clock showed: worded as {@link formatStep} does, by the calendar
 * alone. */
export function formatToldStep(day: string, hour: number | null, form: "short" | "long" = "short"): string {
  const said = (how: Intl.DateTimeFormatOptions) =>
    new Date(day).toLocaleDateString("en-US", { month: "short", day: "numeric", ...how, timeZone: "UTC" });
  if (hour === null) return form === "short" ? said({}) : said({ weekday: "short", year: "numeric" });
  const time = `${two(hour)}:00`;
  return form === "short" ? time : `${said({})}, ${time}`;
}

/** THE timeline step label, both granularities and both surfaces (axis tick
 * and hover card). Local, like the steps: a day is the reader's calendar
 * day and an hour their clock hour. The long (hover) form names the
 * weekday, or the day an hour belongs to. */
export function formatStep(
  start: number,
  granularity: "hour" | "day",
  form: "short" | "long" = "short",
): string {
  if (granularity === "day") {
    if (form === "short") return formatLocalDay(start);
    return `${WEEKDAYS[new Date(start).getDay()]}, ${formatLocalDay(start, true)}`;
  }
  const time = clock(new Date(start));
  return form === "short" ? time : `${formatLocalDay(start)}, ${time}`;
}
