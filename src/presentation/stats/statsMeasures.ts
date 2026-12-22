import { formatTokens, formatUsd } from "../usage/format";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import { partCost, sumCoverage, type CoveredSum } from "./statsCost";

/**
 * How the Statistics screen speaks of an amount in the measure the reader
 * picked — the switch's words, a sum's figure, a bare value, and the note
 * on what the figures count. Money goes through statsCost, its one voice;
 * every Record here is exhaustive, so a new measure fails to compile until
 * it names itself everywhere.
 */

/** The measures in the switch's order. One choice for every tab that counts,
 * so no tab can rank by one and show the other. */
export const STATS_MEASURES: readonly UsageMeasure[] = ["spend", "tokens"];

/** What Statistics counts until the reader picks otherwise: tokens — the
 * work done, which every row has, before the money only priced rows have
 * (user, 2026-11-15). */
export const DEFAULT_STATS_MEASURE: UsageMeasure = "tokens";

export const MEASURE_LABELS: Record<UsageMeasure, string> = {
  spend: "Spend",
  tokens: "Tokens",
};

/** What a sum adds up to, in the measure: money as `partCost` says it, or
 * its tokens less cache reads. */
export function sumAmount(sum: UsageSum, measure: UsageMeasure): string {
  return measure === "spend" ? partCost(sum.all) : formatTokens(sum.tokens);
}

/** What stands for an amount where nothing was used: never that it was
 * free. */
export const NOTHING_USED: Record<UsageMeasure, string> = { spend: "—", tokens: "0" };

/** The same as {@link sumAmount} of a stretch of time that may hold nothing. */
export function usedAmount(sum: UsageSum, measure: UsageMeasure): string {
  return sum.all.tokens === 0 ? NOTHING_USED[measure] : sumAmount(sum, measure);
}

/** How much a bar or a square of it is drawn by. */
export function sumValue(sum: UsageSum, measure: UsageMeasure): number {
  return measure === "spend" ? (sum.all.costUsd ?? 0) : sum.tokens;
}

/** A bare amount — a chart's bar or axis — in the measure. */
export function formatAmount(value: number, measure: UsageMeasure): string {
  return measure === "spend" ? formatUsd(value, { approx: true }) : formatTokens(value);
}

/** A change, in words and in the tone it is read in (changeView). */
export interface ChangeView {
  text: string;
  tone: "good" | "bad" | "flat";
}

/** A relative change as the screen shows it. Spending less reads as good;
 * tokens are the work done, not a cost — their change carries no tone. */
export function changeView(change: number, measure: UsageMeasure): ChangeView {
  const pct = Math.round(change * 100);
  if (pct === 0) return { text: "±0%", tone: "flat" };
  const text = pct > 0 ? `↑ ${pct}%` : `↓ ${-pct}%`;
  if (measure === "tokens") return { text, tone: "flat" };
  return { text, tone: pct > 0 ? "bad" : "good" };
}

/** What stands beside the figures that a tab's note speaks of. */
export interface NoteBeside {
  /** The tab shows cache reads, which Tokens leave out. */
  cacheReads?: boolean;
  /** How much of the figures was written to the cache. */
  cacheWrites?: UsagePart;
}

/** What the figures count, said once under a tab: the money's source and
 * coverage, or which tokens. The one note of every tab. */
export function measureNote(sum: CoveredSum, measure: UsageMeasure, { cacheReads = false, cacheWrites }: NoteBeside = {}): string {
  const written = cacheWrites !== undefined && cacheWrites.tokens > 0 ? cacheWrites : null;
  if (measure === "spend") {
    const known = written !== null && written.costUsd !== null;
    return `${sumCoverage(sum)}${known ? ` Cache writes are ${partCost(written)} of the total.` : ""}`;
  }
  const amount = written === null ? "" : ` (${formatTokens(written.tokens)})`;
  return `Tokens count input, output and cache writes${amount}.${cacheReads ? " Cache reads are shown beside them." : ""}`;
}

/** Why a chart in the measure has nothing to draw, or null when it has:
 * no usage at all — `noUsage`, the period's own words for it, null when
 * there was some — or, in money, usage none of which is `priced`. Tokens are
 * known for every row. */
export function nothingToDraw(noUsage: string | null, priced: boolean, measure: UsageMeasure): string | null {
  if (noUsage !== null) return noUsage;
  return measure === "spend" && !priced ? "None of this usage has a known price." : null;
}
