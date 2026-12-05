import { formatAge, usageStale, windowReadAt, type UsageLevel, type UsageWindow } from "../domain/usage";
import { panelWindowLines, type WindowForecast } from "../domain/usage/windowForecast";

/**
 * Presentation rules every usage surface shares — the top-bar panel, the
 * chips and the Stats Providers cards. One owner each, so the surfaces
 * cannot drift apart.
 */

/** The class that colours a reading by its level: amber or red near a
 * limit, none while calm. */
export function usageLevelClass(level: Exclude<UsageLevel, "ok"> | null | undefined): string | undefined {
  return level ? `usage-level--${level}` : undefined;
}

/** A piece of text and the class that colours it, if any. */
export interface ToneText {
  text: string;
  className?: string;
}

/** How long ago an account last reported: "Updated 5m ago". */
export function reportedAgeCaption(reportedAt: number, now: number): string {
  return `Updated ${formatAge(reportedAt, now)}`;
}

/** The age of a window older than its account's report — one a partial
 * report left alone — once that age is stale: the account's own caption
 * would call it fresh. Null for every other window. */
export function windowReadingAge(
  account: { reportedAt: number },
  window: Pick<UsageWindow, "readAt">,
  now: number,
): ToneText | null {
  const readAt = windowReadAt(account, window);
  if (readAt >= account.reportedAt || !usageStale(readAt, now)) return null;
  return { text: reportedAgeCaption(readAt, now), className: usageLevelClass("warn") };
}

/** Everything the popover says under a window, in order: the run-out that
 * beats the reset, the reset ([`panelWindowLines`]), and how old the
 * window's reading is when older than its account says ([`windowReadingAge`]). */
export function panelWindowCaptions(
  account: { reportedAt: number },
  window: UsageWindow,
  forecast: WindowForecast,
  now: number,
): ToneText[] {
  const lines = panelWindowLines(window, forecast, now).map(({ text, level }) => {
    const className = usageLevelClass(level);
    return className ? { text, className } : { text };
  });
  const age = windowReadingAge(account, window, now);
  return age ? [...lines, age] : lines;
}
