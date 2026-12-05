import { windowBounds, type ExtraUsage } from "@keepdeck/plugin-api";
import { panelWindows, usageStale } from "./format";
import type { WindowReport } from "./reportJournal";
import type { UsageRow } from "./history/event";
import { usageTimeline, type TimelineGranularity, type UsageStep } from "./stats/fold";
import type { Span } from "./stats/period";
import { DAY_MS } from "./time";
import { windowExpired, windowReadAt, type AccountUsage, type UsageWindow } from "./usage";
import { accountWindowForecasts, type WindowForecast } from "./windowForecast";

/**
 * The Stats Limits view — one row per provider rate-limit window,
 * joining the provider's own account report (how much of the limit is gone)
 * with the durable event ledger (what this machine actually spent inside
 * that window). The two sides stay labeled as such: neither is ever derived
 * from the other.
 */

export interface ProviderWindowRow {
  /** Unique within one snapshot — two windows sharing a duration and scope
   * (codex can report several duration-less account windows) still get
   * distinct identities, so list rendering never collides. */
  id: string;
  agent: string;
  window: UsageWindow;
  /** The window's journal series and forecast, from THE one join
   * ([`accountWindowForecasts`]) — the card renders them, never re-derives. */
  reports: readonly WindowReport[];
  forecast: WindowForecast;
  /** When this window was read: its account's report, or earlier for a
   * window a partial report left alone. */
  reportedAt: number;
  /** The reset instant has passed: the report describes the PREVIOUS
   * window, and the current one's boundaries are unknown. */
  expired: boolean;
  /** The report aged past the trust threshold — numbers render demoted. */
  stale: boolean;
  /** The window's own span on the calendar, start to reset ([`windowSpan`]). */
  span: Span | null;
  /** This machine's usage inside the span so far, step by step on the
   * reader's calendar ([`windowSteps`]) — quiet steps included, so a gap
   * reads as one. Null without a span, and for a scoped
   * window: a limit on one model or bucket cannot claim this machine's
   * unscoped usage as its own. */
  usage: UsageStep[] | null;
}

/**
 * A window's span — from its start to its reset — when it can be placed on
 * the calendar: alive, and where the contract's [`windowBounds`] puts it
 * (the start its plugin stated, else its length back from the reset). "Since
 * the last known reset" is no fallback for an expired one — a long-expired
 * 5h window once rendered a week of usage as its own.
 */
export function windowSpan(window: UsageWindow, now: number): Span | null {
  if (windowExpired(window, now)) return null;
  return windowBounds(window);
}

/** A window of two days or more is told by the reader's calendar days, a
 * shorter one by the hour. */
export function windowSteps(span: Span): TimelineGranularity {
  return span.to - span.from >= 2 * DAY_MS ? "day" : "hour";
}

/** One provider's card: identity and report freshness once, windows inside.
 * The grouping is domain data, not a view fold — every row of a group comes
 * from the same account report by construction. */
export interface ProviderWindowGroup {
  agent: string;
  reportedAt: number;
  stale: boolean;
  rows: ProviderWindowRow[];
  /** Money the account can spend beyond its plan, when its provider has it. */
  extraUsage: ExtraUsage | null;
  /** There are windows, and every one this account reported has since
   * reset, so nothing here describes the present — never for a group of
   * Extra Usage alone. A domain question, not a rendering one — a
   * `keepdeck status` printer needs the same answer to know whether to
   * qualify the percentages it prints. Guaranteed meaningful because a
   * group with no rows is never emitted; `[].every()` would say yes. */
  idle: boolean;
}

/** Every reported provider as a group: providers alphabetical, each
 * provider's windows account-wide first, shortest first (the panel order
 * users already know from the chip popover). */
export function providerWindowGroups(
  accounts: ReadonlyMap<string, AccountUsage>,
  events: readonly UsageRow[],
  byKey: ReadonlyMap<string, readonly WindowReport[]>,
  now: number,
): ProviderWindowGroup[] {
  const groups: ProviderWindowGroup[] = [];
  for (const agent of [...accounts.keys()].sort()) {
    const account = accounts.get(agent);
    if (account?.kind !== "reported") continue;
    const own = events.filter((event) => event.agent === agent);
    const windows = panelWindows(account);
    const forecasts = accountWindowForecasts(agent, account, byKey, now);
    const rows = windows.flatMap((window, index): ProviderWindowRow[] => {
      // panelWindows sorts a shallow copy, so object identity survives
      // into the join's map, minted over the account's own order. If
      // that invariant ever breaks, drop the ROW — the same degradation
      // the popover chose — never throw the whole tab.
      const joined = forecasts.get(window);
      if (!joined) return [];
      const readAt = windowReadAt(account, window);
      return [
        {
          id: `${joined.key}\0${index}`,
          agent,
          window,
          reports: joined.reports,
          forecast: joined.forecast,
          reportedAt: readAt,
          expired: windowExpired(window, now),
          stale: usageStale(readAt, now),
          ...windowUsage(window, own, now),
        },
      ];
    });
    // A card with nothing to say — no window row, no Extra Usage — would
    // render a name over nothing AND suppress the honest "no provider
    // reports yet" empty state. One guard covers every way rows can vanish:
    // an empty report (an account with no limit to show — codex's uncapped
    // member) and the identity-miss drop above. Extra Usage alone is a
    // card: money spent beyond a plan describes the present.
    const extraUsage = account.extraUsage ?? null;
    if (rows.length === 0 && extraUsage === null) continue;
    groups.push({
      agent,
      reportedAt: account.reportedAt,
      stale: usageStale(account.reportedAt, now),
      rows,
      extraUsage,
      idle: rows.length > 0 && rows.every((row) => row.expired),
    });
  }
  return groups;
}

function windowUsage(
  window: UsageWindow,
  own: readonly UsageRow[],
  now: number,
): Pick<ProviderWindowRow, "span" | "usage"> {
  const span = windowSpan(window, now);
  if (span === null || window.scope !== undefined) return { span, usage: null };
  const sofar = { from: span.from, to: Math.min(now, span.to) + 1 };
  // The bars count work — tokens — not money at list price, which no
  // subscription limit is counted in.
  return { span, usage: usageTimeline(own, sofar, windowSteps(span), "tokens") };
}
