import type { UsageRow } from "../../domain/usage/history/event";
import { usageTimeline, type TimelineGranularity, type UsageStep } from "../../domain/usage/stats/fold";
import type { Span } from "../../domain/usage/stats/period";
import { DAY_MS } from "../../domain/usage/time";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { panelWindows, reportedAgents, windowNames, type ReportedAgent } from "../usage/limitWindows";

/**
 * The Limits tab's rows: each provider's windows, as the core tells them,
 * beside what this machine spent inside each. The two stay apart as such:
 * neither is ever worked out from the other.
 */

export interface LimitRow {
  window: WindowStanding;
  /** Told apart from the others of its agent. */
  name: string;
  /** From the window's beginning to its reset; null for one that is over —
   * where the present one lies is not known — or that says too little. */
  span: Span | null;
  /** This machine's usage in the span so far, step by step on the reader's
   * calendar ([`windowSteps`]), quiet steps included. Null without a span,
   * and for a window of one model or bucket: it cannot claim all of this
   * machine's usage as its own. */
  usage: UsageStep[] | null;
}

/** One provider's card. */
export interface LimitGroup {
  agent: ReportedAgent;
  /** The account's own windows first, shortest first. */
  rows: LimitRow[];
}

/** A window of two days or more is told by the reader's calendar days, a
 * shorter one by the hour. */
export function windowSteps(span: Span): TimelineGranularity {
  return span.to - span.from >= 2 * DAY_MS ? "day" : "hour";
}

/** Every provider with something to show — a window, or money beyond its
 * plan; a name over nothing would hide that no provider has reported. */
export function limitGroups(standing: LimitsStanding, usage: readonly UsageRow[]): LimitGroup[] {
  return reportedAgents(standing).flatMap((agent) => {
    const { windows, extraUsage } = agent.account;
    if (windows.length === 0 && extraUsage === undefined) return [];
    const own = usage.filter((row) => row.agent === agent.agent);
    const nameOf = windowNames(windows);
    return [{ agent, rows: panelWindows(windows).map((window) => ({ window, name: nameOf(window, "long"), ...inside(window, own, standing.at) })) }];
  });
}

function inside(window: WindowStanding, own: readonly UsageRow[], now: number): Pick<LimitRow, "span" | "usage"> {
  const { beginsAt, resetsAt } = window;
  if (window.over || beginsAt === null || resetsAt === null) return { span: null, usage: null };
  const span = { from: beginsAt, to: resetsAt };
  if (window.scope !== undefined) return { span, usage: null };
  // Work — tokens — not money at list price, which no subscription's limit
  // is counted in.
  return { span, usage: usageTimeline(own, { from: span.from, to: Math.min(now, span.to) + 1 }, windowSteps(span), "tokens") };
}
