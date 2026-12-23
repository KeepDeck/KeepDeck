import type { UsagePeriod } from "../../ipc/generated/usage/UsagePeriod";

/**
 * The Statistics period, on the READER'S calendar: today, the last 7, 30
 * or 90 calendar days with today among them, or the whole ledger. Calendar
 * days rather than a rolling window, so "7 days" starts at a midnight the
 * reader can name and the chart's first bar is a whole day.
 */
export type StatsPeriod = 1 | 7 | 30 | 90 | "all";

/** The period switcher's order and labels — exhaustive by construction: a
 * new StatsPeriod member fails to compile until it names itself, so a
 * period can never exist that the switcher silently omits. Calendar
 * periods: "Today" and "N days", never "24h". */
export const USAGE_PERIODS: readonly StatsPeriod[] = [1, 7, 30, 90, "all"];

export const PERIOD_LABELS: Record<StatsPeriod, string> = {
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
