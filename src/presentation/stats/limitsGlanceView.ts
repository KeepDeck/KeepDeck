import { formatCountdown } from "../../domain/usage";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import type { ToneText } from "../usage/limitWords";
import type { ProviderCardView, ProvidersView } from "./providersView";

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
  /** The provider's stale report age, in the name cell of its second
   * window's line — the cell under its name that is empty anyway. */
  age: ToneText | null;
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
  /** The report age of a provider with ONE window, said on a short line
   * under its name — only when it is old enough to doubt. With more
   * windows it sits on the second line instead (GlanceWindowView.age). */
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

/** `now` is the instant the cards were settled for. */
export function limitsGlanceView(view: ProvidersView, now: number): LimitsGlanceView {
  const head = { title: "Limits now", link: "Limits →" };
  if (view.kind === "loading") return { ...head, providers: [], empty: view.text };
  // A glance at windows: a card of Extra Usage alone has none to show.
  const cards = view.kind === "cards" ? view.cards.filter((card) => card.windows.length > 0) : [];
  if (cards.length === 0) return { ...head, providers: [], empty: "No provider reports yet." };
  return { ...head, providers: cards.map((card) => glanceProvider(card, now)), empty: null };
}

/** The report age belongs to the provider, so it is said under the
 * provider's name: in the empty name cell of its second window's line, or
 * on a line of its own when there is no second window. */
function glanceProvider(card: ProviderCardView, now: number): GlanceProviderView {
  const stale = card.age.className === undefined ? null : card.age;
  const ownLine = card.windows.length < 2;
  return {
    agent: card.agent,
    windows: card.windows.map((window, index) => {
      // Only a verdict with a level is a warning; a calm forecast carries none.
      const alarm = window.verdict?.className === undefined ? undefined : window.verdict;
      return {
        id: window.id,
        agent: index === 0 ? card.agent : null,
        age: index === 1 ? stale : null,
        label: window.label,
        percent: window.percent,
        window: window.window,
        reset: window.window.over ? "reset" : (formatCountdown(window.window.resetsAt, now) ?? ""),
        alarm: alarm === undefined ? null : { text: alarm.text, className: alarm.className },
      };
    }),
    age: ownLine ? stale : null,
  };
}
