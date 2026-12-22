import type { UsageRow } from "../../domain/usage/history/event";
import { breakdown, measureChange, rowsIn, statsTotals, usageTimeline, type StatsTotals, type UsageStep } from "../../domain/usage/stats/fold";
import { amountOf, type StatsMeasure } from "../../domain/usage/stats/measure";
import { weekSpans, type WeekSpans } from "../../domain/usage/stats/weekly";
import { formatLocalDay, formatStep } from "../format";
import { formatShare, formatTokens, formatUsd } from "../usage/format";
import { changeView, displayAmount, type ChangeView } from "./statsMeasures";
import { modelNames } from "./statsNames";

/**
 * The weekly digest, still folded from the ledger's rows: until the core
 * decides when it is due and hands over its figures. It is worded by
 * weekWords.ts from then on, as the Weekly tab is now.
 */

const LIST_TOP = 3;

/** What the week came to and what it went on. */
interface WeekReportView {
  week: WeekSpans;
  /** The week's usage as folded — the digest words it without the dialog's
   * "+" legend. */
  totals: StatsTotals;
  headline: { label: string; value: string; change: ChangeView | null; caption: string };
  lines: string[];
}

/** The key a model was booked under: it carries its provider, so two
 * providers of one model stay two groups. */
const modelKey = (row: UsageRow) => row.model ?? "";

/** The report's words that change with the measure. Exhaustive: a new
 * measure names its own or fails to compile. */
const REPORT_WORDS: Record<StatsMeasure, { headline: [thatWeek: string, thisWeek: string]; share: string; day: string }> = {
  spend: { headline: ["Spent that week", "Spent this week"], share: "of the spend", day: "the costliest day" },
  tokens: { headline: ["Tokens that week", "Tokens this week"], share: "of the tokens", day: "the busiest day" },
};

/** The reported week in words: this week while it runs, that week once it
 * is over. */
const weekPhrase = (week: WeekSpans) => (week.complete ? "that week" : "this week");

function weekReportView(rows: readonly UsageRow[], now: number, back: number, measure: StatsMeasure): WeekReportView {
  const words = REPORT_WORDS[measure];
  const week = weekSpans(now, back);
  const current = rowsIn(rows, week.current);
  const totals = statsTotals(current);
  const change = measureChange(totals, statsTotals(rowsIn(rows, week.prior)), measure);
  const days = usageTimeline(current, week.current, "day", measure);
  const top = days.reduce<UsageStep | null>((best, day) => (best === null || amountOf(day, measure) > amountOf(best, measure) ? day : best), null);
  const models = breakdown(current, [], modelKey, LIST_TOP, measure);
  const names = modelNames(models);
  const [topModel] = models;
  const lines: string[] = [];
  if (topModel !== undefined && topModel.folded === 0 && topModel.amount > 0) {
    lines.push(
      `${names.get(topModel.key)?.name ?? topModel.key} ran ${formatShare(topModel.share)} ${words.share}; ` +
        `output was ${formatTokens(totals.outputTokens)} tokens, reasoning included.`,
    );
  }
  // What the cache saved is money; said only where money is counted.
  if (measure === "spend" && totals.pricedEvents > 0 && totals.savedUsd > 0) {
    lines.push(
      `Cache reads cost ${formatUsd(totals.savedUsd, { approx: true })} less than the same tokens as input would have, at list price.`,
    );
  }
  if (totals.sessions > 0) {
    const day = top !== null && amountOf(top, measure) > 0
      ? `; ${words.day} was ${formatStep(top.start, "day", "long")} (${displayAmount(top, measure)})`
      : "";
    lines.push(`${totals.sessions} session${totals.sessions === 1 ? "" : "s"} with usage${day}.`);
  }
  return {
    week,
    totals,
    headline: {
      label: words.headline[week.complete ? 0 : 1],
      value: displayAmount(totals, measure),
      change: change === null ? null : changeView(change, measure),
      caption:
        change !== null
          ? week.complete ? "vs the week before" : "vs last week at this point"
          // A fall to nothing keeps its change; nothing against nothing is said.
          : current.length === 0 ? `no usage ${weekPhrase(week)}` : "no comparable week before",
    },
    lines,
  };
}

function weekRange(from: number, to: number): string {
  return `${formatLocalDay(from)} – ${formatLocalDay(to - 1)}`;
}

/** The weekly digest: the last whole week's report as one notification.
 * None for a week with no usage: there is nothing to tell. */
export interface WeeklyDigestView {
  /** The reported week's Monday as a day ordinal — the click opens Weekly
   * on it, and the digest is told once per it, whatever zone reads it. */
  week: number;
  title: string;
  body: string;
}

export function weeklyDigestView(rows: readonly UsageRow[], now: number): WeeklyDigestView | null {
  // The digest tells the week's money: a notification has no switch.
  const report = weekReportView(rows, now, 1, "spend");
  if (report.lines.length === 0) return null;
  const { headline, week, totals } = report;
  const change = headline.change === null ? "" : ` (${headline.change.text} ${headline.caption})`;
  // A notification has no coverage note to explain a "+": it says it.
  const money =
    totals.pricedEvents === 0
      ? "Usage on models without a known price only"
      : `${formatUsd(totals.costUsd, { approx: true })} spent${totals.unpricedTokens > 0 ? ", plus usage on models without a known price" : ""}`;
  return {
    week: week.monday,
    title: `Your week in KeepDeck · ${weekRange(week.current.from, week.current.to)}`,
    body: [`${money}${change}.`, report.lines[0]].join(" "),
  };
}
