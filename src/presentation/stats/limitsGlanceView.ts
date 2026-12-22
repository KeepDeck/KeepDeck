import { formatCountdown } from "../format";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import type { ToneText } from "../usage/limitWords";
import { accountLimitsView, type ProviderCardView, type ProvidersView } from "./providersView";

/**
 * The Overview's glance at the limits: every provider window as one line —
 * bar, percent, time to reset — read off the Limits tab's own cards, so the
 * two can never disagree. The forecast speaks here only when it WARNS, and
 * a stale reading says so: a quiet low percent must never read as safe
 * when it is old or rising fast. The curve and the full captions stay on
 * Limits.
 */

export interface GlanceWindowView {
  id: string;
  /** The provider's name, on its first window's line only. */
  agent: string | null;
  label: string;
  percent: ToneText;
  /** For the shared window bar, which colours itself, and whether it is
   * over. */
  window: WindowStanding;
  /** Time left to the reset, "reset" once it passed, empty when unknown. */
  reset: string;
  /** The forecast's warning, when it has one. */
  alarm: ToneText | null;
}

export interface GlanceProviderView {
  agent: string;
  windows: GlanceWindowView[];
  /** How old its report is, beside its name — only when it is old enough
   * to doubt. */
  age: ToneText | null;
}

export interface LimitsGlanceView {
  title: string;
  /** The door to the Limits tab. */
  link: string;
  providers: GlanceProviderView[];
  /** Said instead when there is none to show. */
  empty: string | null;
}

/** The glance at the limits as told. It draws no curve, so it reads no row of
 * the ledger, and its bars colour themselves. */
export function limitsNowView(limits: LimitsStanding | null): LimitsGlanceView {
  return limitsGlanceView(accountLimitsView({ limits, reply: null, colors: new Map() }), limits?.at ?? 0);
}

/** `now` is the instant the cards were settled for. */
export function limitsGlanceView(view: ProvidersView, now: number): LimitsGlanceView {
  const head = { title: "Limits now", link: "Limits →" };
  if (view.kind === "loading") return { ...head, providers: [], empty: view.text };
  // A glance at windows: a card of Extra Usage alone has none to show.
  const cards = view.kind === "cards" ? view.cards.filter((card) => card.windows.length > 0) : [];
  if (cards.length === 0) return { ...head, providers: [], empty: "No provider reports yet." };
  return { ...head, providers: cards.map((card) => glanceProvider(card, now)), empty: null };
}

function glanceProvider(card: ProviderCardView, now: number): GlanceProviderView {
  return {
    agent: card.agent,
    windows: card.windows.map((window, index) => {
      // Only a verdict with a level is a warning; a calm forecast carries none.
      const alarm = window.verdict?.className === undefined ? undefined : window.verdict;
      return {
        id: window.id,
        agent: index === 0 ? card.agent : null,
        label: window.label,
        percent: window.percent,
        window: window.window,
        reset: window.window.over ? "reset" : (formatCountdown(window.window.resetsAt, now) ?? ""),
        alarm: alarm === undefined ? null : { text: alarm.text, className: alarm.className },
      };
    }),
    age: card.age.className === undefined ? null : card.age,
  };
}
