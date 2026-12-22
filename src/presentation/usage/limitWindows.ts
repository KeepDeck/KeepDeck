import { PERIOD_MINUTES } from "@keepdeck/plugin-api";
import type { UsageLevel } from "../../domain/usage";
import type { AgentLimits } from "../../ipc/generated/limits/AgentLimits";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import type { LimitUrgency } from "../../ipc/generated/limits/LimitUrgency";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";

/**
 * Which of an account's limit windows a surface shows, in what order, under
 * what name and in which colour. How each one stands is told by the core;
 * here is only how it is shown.
 */

/** What an account has: its windows, and money beyond the plan. */
export type ReportedLimits = Extract<AgentLimits["account"], { kind: "reported" }>;

/** An agent whose account has windows, as opposed to one billed by use. */
export type ReportedAgent = Omit<AgentLimits, "account"> & { account: ReportedLimits };

const isReported = (agent: AgentLimits): agent is ReportedAgent => agent.account.kind === "reported";

/** The agents whose accounts were reported with their limits, by name. */
export function reportedAgents(standing: LimitsStanding | null): ReportedAgent[] {
  return (standing?.agents ?? []).filter(isReported);
}

/** What names a window among all: enough for a key, never shown. */
export type WindowName = Pick<WindowStanding, "agent" | "windowMinutes" | "scope" | "meter" | "ordinal">;

export function windowKey({ agent, windowMinutes, scope, meter, ordinal }: WindowName): string {
  return JSON.stringify([agent, windowMinutes, scope, meter, ordinal]);
}

/** A colour's level: none while calm. */
export type LimitLevel = Exclude<UsageLevel, "ok"> | null;

/** Amber at 60% used, red at 80. */
export function limitLevel(usedPct: number): LimitLevel {
  if (usedPct >= 80) return "critical";
  if (usedPct >= 60) return "warn";
  return null;
}

/** The colour a window may wear. One that is over never has any: its
 * percentage is of the window before. Every surface — a chip's value, a
 * bar, a card — asks here. */
export function windowLevel(window: Pick<WindowStanding, "usedPct" | "over">): LimitLevel {
  return window.over ? null : limitLevel(window.usedPct);
}

/** The colour of a limit that runs out: none for one so near its reset that
 * it may as well not. */
export function urgencyLevel(urgency: LimitUrgency): LimitLevel {
  return urgency === "tooClose" ? null : urgency;
}

/** The account's own windows for the chip, shortest first, at most `max`:
 * the chip is a glance. A window of one model or bucket stays in the panel. */
export function chipWindows(windows: readonly WindowStanding[], max = 2): WindowStanding[] {
  return windows.filter((window) => window.scope === undefined).sort(byLength).slice(0, max);
}

/** The chip's windows folded to the one closest to its limit — what the ring
 * says. One that is over is no limit any more, so the live ones are ranked,
 * and only without any does the ring fall back. A tie keeps the shorter one,
 * which resets sooner. */
export function tightestWindow(windows: readonly WindowStanding[]): WindowStanding | null {
  const shown = chipWindows(windows);
  const live = shown.filter((window) => !window.over);
  return (live.length > 0 ? live : shown).reduce<WindowStanding | null>(
    (tightest, window) => (tightest === null || window.usedPct > tightest.usedPct ? window : tightest),
    null,
  );
}

/** Every window for the panel, those of one model or bucket after the
 * account's own. */
export function panelWindows(windows: readonly WindowStanding[]): WindowStanding[] {
  return [...windows].sort((a, b) => Number(a.scope !== undefined) - Number(b.scope !== undefined) || byLength(a, b));
}

/** Shortest first; those without a length last, and equal — `Infinity -
 * Infinity` is no number. */
function byLength(a: WindowName, b: WindowName): number {
  const left = a.windowMinutes ?? Infinity;
  const right = b.windowMinutes ?? Infinity;
  return left === right ? 0 : left - right;
}

/** The name a window earns from its LENGTH — never from its place in a
 * report: codex's plans disagree on which window is primary. Else its scope,
 * else "plan". The chip abbreviates, the panel has room for the word. For a
 * surface that shows one window alone; one that shows several asks
 * [`windowNames`]. */
export function windowLabel(window: Pick<WindowStanding, "windowMinutes" | "scope">, form: "short" | "long" = "short"): string {
  switch (window.windowMinutes) {
    case PERIOD_MINUTES.fiveHours:
      return "5h";
    case PERIOD_MINUTES.day:
      return "day";
    case PERIOD_MINUTES.week:
      return form === "long" ? "week" : "wk";
    case PERIOD_MINUTES.month:
      return form === "long" ? "month" : "mo";
    default:
      return window.scope ?? "plan";
  }
}

export type WindowNames = (window: WindowName, form?: "short" | "long") => string;

/** The names of windows that can be seen together: each its own
 * ([`windowLabel`]), unless two of one agent would read the same. Those with
 * a scope then say it, and those still alike are numbered.
 *
 * `all` is every window there is, not the ones a surface picked: else a chip
 * that shows two of three would number them otherwise than the panel. The
 * numbers go by what names a window, never by use or time, so they stay as
 * its figures change. */
export function windowNames(all: readonly WindowName[]): WindowNames {
  const tails = new Map<string, string>();
  for (const alike of grouped(all, (window) => JSON.stringify([window.agent, windowLabel(window, "long")])).values()) {
    if (alike.length < 2) continue;
    for (const [scope, still] of grouped(alike, saidScope)) {
      [...still].sort(byName).forEach((window, index) => {
        tails.set(windowKey(window), still.length > 1 ? `${scope} ${index + 1}` : scope);
      });
    }
  }
  return (window, form = "short") => `${windowLabel(window, form)}${tails.get(windowKey(window)) ?? ""}`;
}

/** The scope to say after a window's label: none without one, or where the
 * label is the scope already. */
function saidScope(window: WindowName): string {
  return window.scope === undefined || window.scope === windowLabel(window, "long") ? "" : ` · ${window.scope}`;
}

function grouped(windows: readonly WindowName[], of: (window: WindowName) => string): Map<string, WindowName[]> {
  const groups = new Map<string, WindowName[]>();
  for (const window of windows) groups.set(of(window), [...(groups.get(of(window)) ?? []), window]);
  return groups;
}

function byName(a: WindowName, b: WindowName): number {
  const meter = (window: WindowName) => window.meter ?? "";
  return byLength(a, b) || (meter(a) < meter(b) ? -1 : meter(a) > meter(b) ? 1 : 0) || (a.ordinal ?? 0) - (b.ordinal ?? 0);
}
