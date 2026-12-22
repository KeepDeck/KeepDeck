import type { AgentLimits } from "../../ipc/generated/limits/AgentLimits";
import type { ExtraUsageStanding } from "../../ipc/generated/limits/ExtraUsageStanding";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";

/** Limits as the core tells them, for the suites of the surfaces that show
 * them. The instant they were judged at: */
export const LIMITS_NOW = 1_800_000_000_000;
export const MINUTE = 60_000;
export const HOUR = 60 * MINUTE;
export const DAY = 24 * HOUR;

/** A calm 5h window with two hours to go, read just now, with one reading.
 * Where it begins follows from its length unless said, as in the core. */
export function windowStanding(over: Partial<WindowStanding> = {}): WindowStanding {
  const { usedPct = 10, resetsAt = LIMITS_NOW + 2 * HOUR, windowMinutes = 300, readAt = LIMITS_NOW } = over;
  return {
    agent: "claude",
    windowMinutes,
    beginsAt: resetsAt === null || windowMinutes === null ? null : resetsAt - windowMinutes * MINUTE,
    resetsAt,
    usedPct,
    readAt,
    old: false,
    parts: [],
    over: false,
    forecast: { kind: "unknown" },
    observed: [{ at: readAt, usedPct }],
    paceEnds: null,
    ...over,
  };
}

export type ReportedLimits = AgentLimits & { account: { kind: "reported" } };

/** An agent whose account was just reported with these windows. */
export function agentLimits(
  agent: string,
  windows: readonly Partial<WindowStanding>[],
  over: { reportedAt?: number; old?: boolean; extraUsage?: ExtraUsageStanding } = {},
): ReportedLimits {
  const { reportedAt = LIMITS_NOW, old = false, extraUsage } = over;
  return {
    agent,
    reportedAt,
    old,
    account: {
      kind: "reported",
      windows: windows.map((window) => windowStanding({ readAt: reportedAt, old, ...window, agent })),
      ...(extraUsage ? { extraUsage } : {}),
    },
  };
}

/** Fifty of a two-hundred monthly cap spent, a hundred of balance left. */
export function extraUsage(over: Partial<ExtraUsageStanding> = {}): ExtraUsageStanding {
  return { readAt: LIMITS_NOW, old: false, currency: "USD", usedThisMonth: 50, monthlyCap: 200, balance: 100, ...over };
}

export function limitsStanding(agents: AgentLimits[], at = LIMITS_NOW, number = 1): LimitsStanding {
  return { number, at, agents };
}
