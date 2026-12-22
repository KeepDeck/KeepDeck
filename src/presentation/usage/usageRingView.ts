import type { UsageDisplay } from "../../domain/settings";
import { formatAge } from "../format";
import { formatPct } from "./format";
import { chipWindows, tightestWindow, windowLevel, windowNames, type LimitLevel, type ReportedAgent } from "./limitWindows";
import { windowValue, type ToneText } from "./limitWords";

/** One subscription's ring in the top bar, settled — the component maps it. */
export interface UsageRingView {
  /** How full the ring is drawn, 0–100: the tightest window's use. */
  fill: number;
  /** The number beside it, that window's; null while there is none. */
  value: ToneText | null;
  /** Colour only near the limit; null while calm or over. */
  level: LimitLevel;
  stale: boolean;
  /** Every chip window, spelled out — the ring shows one number, the hover
   * gives the rest. */
  title: string;
}

/** `agent` is undefined before its first report. */
export function usageRingView(label: string, agent: ReportedAgent | undefined, now: number, display: UsageDisplay): UsageRingView {
  if (agent === undefined) {
    return { fill: 0, value: null, level: null, stale: false, title: `${label}: waiting for the first report` };
  }
  const { windows } = agent.account;
  const nameOf = windowNames(windows);
  const window = tightestWindow(windows);
  // The ring shows one window's number, so it is as old as that reading:
  // one a report of others alone left as it was can be older than its account.
  const { readAt, old } = window ?? { readAt: agent.reportedAt, old: agent.old };
  const readings = chipWindows(windows)
    .map((shown) => `${nameOf(shown)} ${formatPct(shown.usedPct, display)}`)
    .join(" · ");
  return {
    fill: window ? Math.min(100, Math.max(0, window.usedPct)) : 0,
    value: window ? windowValue(window, display) : null,
    level: window ? windowLevel(window) : null,
    stale: old,
    title: old
      ? `${label}: showing data from ${formatAge(readAt, now)}${readings ? ` — ${readings}` : ""}`
      : `${label}${readings ? ` · ${readings}` : ""}`,
  };
}
