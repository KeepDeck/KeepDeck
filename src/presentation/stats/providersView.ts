import { formatAge, formatMoment } from "../format";
import { formatPct } from "../usage/format";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { extraUsageView, type ExtraUsageView } from "../usage/extraUsageView";
import { urgencyLevel, windowKey, windowLevel, type LimitLevel } from "../usage/limitWindows";
import { readingAge, reportedAgeCaption, toned, windowPartsCaption, windowResetCaption, windowVerdict, type ToneText } from "../usage/limitWords";
import { seriesColorFor } from "../usagePalette";
import { limitGroups, type LimitGroup, type LimitRow } from "./limitRows";
import { limitsChartView, type LimitsChartView } from "./limitsChartView";

/**
 * The Limits tab's provider cards, settled. One card per provider — one
 * subscription, one card (user, 2026-11-15) — and in it each live window
 * beside its own chart on its own clock: the 5h window's hours are a
 * sliver of the week's days, so a band on the week's chart showed nothing
 * of it. The most urgent window first, the most urgent provider first.
 * The component renders this and decides nothing.
 */

export interface ProviderWindowView {
  id: string;
  label: string;
  percent: ToneText;
  /** The window as told: for the shared bar, which colours itself, and
   * whether it is over. */
  window: WindowStanding;
  /** Where its use went, when its provider said ([`windowPartsCaption`]). */
  parts: string | null;
  /** When it resets: "resets in 5d 22h · Sat 17:00". */
  reset: string;
  /** The forecast in words; a warning carries its level's class. Null for a
   * window that has reset. */
  verdict: ToneText | null;
  /** How old this window's own reading is, when older than its card says
   * and stale ([`readingAge`]). */
  age: ToneText | null;
}

export interface ProviderCardView {
  agent: string;
  color: string;
  updated: ToneText;
  /** The report's age alone ("3h ago"), toned as `updated` — for a place
   * that already says whose report it is. */
  age: ToneText;
  /** Every window, the account's panel order: shortest first. */
  windows: ProviderWindowView[];
  /** Each live window with a clock to draw, beside its own chart — the 5h
   * window on its hours, the week on its days — the most urgent on top. */
  charted: { window: ProviderWindowView; chart: LimitsChartView }[];
  /** Money the account can spend beyond its plan, when it has any. */
  extraUsage: ExtraUsageView | null;
  /** The windows with no chart to draw — reset, or without a span — as
   * small tiles in a row. */
  others: ProviderWindowView[];
}

export type ProvidersView =
  /** Nothing to show: not known yet, or no provider has reported. */
  | { kind: "loading" | "empty"; text: string }
  | {
      kind: "cards";
      title: string;
      cards: ProviderCardView[];
    };

function windowView({ window, name }: LimitRow, account: { reportedAt: number }, now: number): ProviderWindowView {
  return {
    id: windowKey(window),
    label: name,
    percent: toned(formatPct(window.usedPct, "used"), windowLevel(window)),
    window,
    parts: windowPartsCaption(window),
    reset: window.over
      ? "reset — waiting for its next report"
      : [windowResetCaption(window, now, "long"), window.resetsAt === null ? "" : formatMoment(window.resetsAt, now)].filter(Boolean).join(" · "),
    verdict: windowVerdict(window, now),
    age: readingAge(account, window, now),
  };
}

const SEVERITY = { critical: 2, warn: 1 } as const;

/** How pressing a window is: the severity of its forecast's warning, how
 * soon it runs out, and how full it is. */
interface Urgency {
  severity: number;
  outAt: number;
  fullest: number;
}

const CALM: Urgency = { severity: 0, outAt: Infinity, fullest: 0 };

function urgency({ window: { over, forecast, usedPct: fullest } }: LimitRow): Urgency {
  if (over) return CALM;
  const level = forecast.kind === "out" ? urgencyLevel(forecast.urgency) : null;
  if (forecast.kind !== "out" || level === null) return { ...CALM, fullest };
  return { severity: SEVERITY[level], outAt: forecast.outAt, fullest };
}

/** THE order of pressing things — windows inside a card, and cards by their
 * most pressing window: the severest warning first, then the soonest
 * run-out, then the fullest. */
function moreUrgentFirst(a: Urgency, b: Urgency): number {
  return b.severity - a.severity || a.outAt - b.outAt || b.fullest - a.fullest;
}

function mostUrgent(group: LimitGroup): Urgency {
  return group.rows.map(urgency).sort(moreUrgentFirst)[0] ?? CALM;
}

export function providersView(
  groups: readonly LimitGroup[],
  now: number,
  colors: ReadonlyMap<string, string>,
): ProvidersView {
  if (groups.length === 0) {
    return {
      kind: "empty",
      text: "No provider reports yet. Windows appear once a CLI reports its account limits.",
    };
  }
  // Most urgent first; the groups arrive alphabetical and the sort is stable.
  const cards = [...groups]
    .sort((left, right) => moreUrgentFirst(mostUrgent(left), mostUrgent(right)))
    .map((group): ProviderCardView => {
    const { agent, reportedAt, account } = group.agent;
    const stale: LimitLevel = group.agent.old ? "warn" : null;
    const views = new Map(group.rows.map((row) => [row, windowView(row, group.agent, now)]));
    const charted = [...group.rows]
      .sort((left, right) => moreUrgentFirst(urgency(left), urgency(right)))
      .flatMap((row) => {
        const chart = limitsChartView(row, now);
        const window = views.get(row);
        return chart === null || window === undefined ? [] : [{ window, chart }];
      });
    const drawn = new Set(charted.map((entry) => entry.window));
    const windows = [...views.values()];
    return {
      agent,
      color: seriesColorFor(colors, agent),
      updated: toned(reportedAgeCaption(reportedAt, now), stale),
      age: toned(formatAge(reportedAt, now), stale),
      windows,
      charted,
      others: windows.filter((window) => !drawn.has(window)),
      extraUsage: account.extraUsage ? extraUsageView(group.agent, account.extraUsage, now) : null,
    };
  });
  return {
    kind: "cards",
    title: "Providers",
    cards,
  };
}

/** Said until the limits kept by earlier launches are read. */
const LOADING_LIMITS = "Loading limits…";

/** THE Limits pipeline — the limits as told, joined with what this machine
 * used in their windows and settled as cards — in one place, so the Limits tab and Overview's glance
 * read the very same cards. Its clock is the instant they were judged at. */
export function accountLimitsView(input: {
  limits: LimitsStanding | null;
  /** The core's answer to `windowQuestions`; null where nobody asked. */
  reply: UsageReply | null;
  colors: ReadonlyMap<string, string>;
}): ProvidersView {
  const { limits, reply, colors } = input;
  if (limits === null) return { kind: "loading", text: LOADING_LIMITS };
  return providersView(limitGroups(limits, reply), limits.at, colors);
}
