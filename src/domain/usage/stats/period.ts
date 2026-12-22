/**
 * The Statistics period, on the READER'S calendar: today, the last 7, 30
 * or 90 calendar days with today among them, or the whole ledger. Calendar
 * days rather than a rolling window, so "7 days" starts at a midnight the
 * reader can name and the chart's first bar is a whole day.
 */
export type StatsPeriod = 1 | 7 | 30 | 90 | "all";

/** A half-open stretch of time, `[from, to)`. */
export interface Span {
  from: number;
  to: number;
}

export function inSpan(at: number, span: Span): boolean {
  return at >= span.from && at < span.to;
}
