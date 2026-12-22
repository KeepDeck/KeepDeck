import type { UsageDisplay } from "../../domain/settings";
import { formatAge, formatCountdown } from "../format";
import { formatPct } from "./format";
import type { LimitForecast } from "../../ipc/generated/limits/LimitForecast";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { urgencyLevel, windowLevel, type LimitLevel } from "./limitWindows";

/**
 * What every surface says of a limit — the top bar's chips and panel, the
 * Statistics cards and the notice alike. One owner for each phrase, so the
 * surfaces cannot drift apart. Every time left is counted from `now`, the
 * instant the limits were judged at.
 */

/** The class that colours a reading by its level, none while calm. */
export function usageLevelClass(level: LimitLevel): string | undefined {
  return level ? `usage-level--${level}` : undefined;
}

/** A piece of text and the class that colours it, if any. */
export interface ToneText {
  text: string;
  className?: string;
}

export function toned(text: string, level: LimitLevel): ToneText {
  const className = usageLevelClass(level);
  return className ? { text, className } : { text };
}

/** A window's percentage the way the reader counts it, in its level's
 * colour, or dimmed for one that is over. */
export function windowValue(window: Pick<WindowStanding, "usedPct" | "over">, display: UsageDisplay): ToneText {
  const text = formatPct(window.usedPct, display);
  return window.over ? { text, className: "usage-window--expired" } : toned(text, windowLevel(window));
}

/** How long ago an account last reported: "Updated 5m ago". */
export function reportedAgeCaption(reportedAt: number, now: number): string {
  return `Updated ${formatAge(reportedAt, now)}`;
}

/** The age of a reading older than its account's report — a window or Extra
 * Usage a report of others alone left as it was — once it is old: the
 * account's own caption would call it fresh. Null for every other one. */
export function readingAge(
  account: { reportedAt: number },
  reading: Pick<WindowStanding, "readAt" | "old">,
  now: number,
): ToneText | null {
  if (reading.readAt >= account.reportedAt || !reading.old) return null;
  return toned(reportedAgeCaption(reading.readAt, now), "warn");
}

/** Where a window's use went, when its provider said — "kimi 15% · code
 * 25%": each part as used, whatever way the user reads the window, to the
 * nearest percent, as kimi writes them. A part describes; only the limit's
 * own percentage rounds up, so as never to understate how near it is. */
export function windowPartsCaption({ parts }: Pick<WindowStanding, "parts">): string | null {
  return parts.length > 0 ? parts.map((part) => `${part.name} ${Math.round(part.usedPct)}%`).join(" · ") : null;
}

/** When a window resets: a countdown, or that its provider did not say, or
 * that it is a plan's balance, spent and topped up. Of one that is over the
 * panel ("short") says nothing — its dimmed percentage reads as old already —
 * while the card ("long") spells it out: the grey bar alone read as a bug. */
export function windowResetCaption(
  window: Pick<WindowStanding, "resetsAt" | "windowMinutes" | "over">,
  now: number,
  form: "short" | "long" = "short",
): string {
  if (window.over) return form === "long" ? "reset passed" : "";
  const countdown = formatCountdown(window.resetsAt, now);
  if (countdown) return `resets in ${countdown}`;
  return window.windowMinutes !== null ? "reset unknown" : "plan allowance";
}

/** That a limit runs out, in the two places a sentence has for it: "join"
 * goes on with one ("claude 5h window hits the limit in ~12m"), "lead"
 * begins one ("Will hit the limit in ~12m"). "The limit", not "100%": the
 * reader needs the thing they run into, not a number. */
export function runOutPhrase(outAt: number, now: number, form: "join" | "lead"): string {
  const countdown = formatCountdown(outAt, now);
  // It is here: there is nothing to count down to.
  if (countdown === null) return form === "lead" ? "Limit reached" : "limit reached";
  return `${form === "lead" ? "Will hit" : "hits"} the limit in ~${countdown}`;
}

/** The forecast on a line of its own, the verdict first: the run-out, or
 * what is left at the reset, or why there is no forecast. Null for a window
 * that is over: "no forecast" would blame the reports for the clock. */
export function windowVerdict({ over, forecast }: Pick<WindowStanding, "over" | "forecast">, now: number): ToneText | null {
  return over ? null : verdict(forecast, now);
}

function verdict(forecast: LimitForecast, now: number): ToneText {
  switch (forecast.kind) {
    case "out":
      return toned(runOutPhrase(forecast.outAt, now, "lead"), urgencyLevel(forecast.urgency));
    case "lasts":
      // What is left, in the way every surface rounds it: the used side up.
      return { text: `Won't hit the limit · ~${formatPct(forecast.endPct, "left")}` };
    case "idle":
      return { text: "Not spending right now" };
    case "contradictory":
      return { text: "No forecast — the recent reports don't add up" };
    case "unknown":
      return { text: "No forecast yet — too few recent reports" };
  }
}

/** Everything the panel says under a window, in order: where its use went,
 * the run-out before the reset, the reset — both, since how long the wait is
 * after it is asked as well — and the reading's age when it is old. */
export function panelWindowCaptions(account: { reportedAt: number }, window: WindowStanding, now: number): ToneText[] {
  const { forecast } = window;
  const parts = windowPartsCaption(window);
  const reset = windowResetCaption(window, now);
  const age = readingAge(account, window, now);
  return [
    ...(parts === null ? [] : [{ text: parts }]),
    ...(forecast.kind === "out" ? [toned(runOutPhrase(forecast.outAt, now, "join"), urgencyLevel(forecast.urgency))] : []),
    ...(reset === "" ? [] : [{ text: reset }]),
    ...(age === null ? [] : [age]),
  ];
}

