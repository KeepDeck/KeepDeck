import { formatUsd } from "../usage/format";
import type { CostTally } from "../../domain/usage/history/event";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";

/**
 * How the Statistics screen speaks of money: a cost figure, and the note
 * on where the figures come from. Every money fold hands its CostTally
 * here; none phrases it itself.
 */

/** A cost aggregate: "—" until at least one event carried a price —
 * nothing priced must never read as "free" — and a "+" on a sum that has
 * unpriced usage in it, which the coverage note explains. */
export function displayCost(cost: Pick<CostTally, "costUsd" | "pricedEvents" | "unpricedTokens">): string {
  return partCost({ costUsd: cost.pricedEvents === 0 ? null : cost.costUsd, unpriced: cost.unpricedTokens });
}

/** The same of a part of a sum the core tells: all of it, or one class. */
export function partCost({ costUsd, unpriced }: Pick<UsagePart, "costUsd" | "unpriced">): string {
  if (costUsd === null) return "—";
  return `${formatUsd(costUsd, { approx: true })}${unpriced > 0 ? "+" : ""}`;
}

const COST_SOURCE =
  "Costs are estimated from each model maker's list price at the time of the call (models.dev), not subscription charges.";

/** What the note on costs takes of a sum. */
export type CoveredSum = Pick<UsageSum, "all" | "approximate">;

/** That of a tally of rows. */
export function tallySum(totals: CostTally & { totalTokens: number }): CoveredSum {
  return {
    all: { tokens: totals.totalTokens, costUsd: totals.pricedEvents === 0 ? null : totals.costUsd, unpriced: totals.unpricedTokens },
    approximate: totals.approximateEvents > 0,
  };
}

/** The one text that says where the money figures come from and how much of
 * the usage they cover. */
export function sumCoverage({ all, approximate }: CoveredSum): string {
  if (all.costUsd === null || all.tokens === 0) {
    return all.tokens === 0
      ? COST_SOURCE
      : "No model in this period has a known price. Token totals remain available.";
  }
  const notes = [COST_SOURCE];
  if (approximate) {
    notes.push("Some are approximate, priced by the nearest known rate.");
  }
  if (all.unpriced > 0) {
    const share = (all.unpriced / all.tokens) * 100;
    notes.push(
      `${share < 1 ? "<1" : Math.round(share)}% of tokens ran on models without a known price and are not counted; a sum marked “+” leaves them out.`,
    );
  }
  return notes.join(" ");
}
