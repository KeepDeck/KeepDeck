import { formatShare, formatUsd } from "../usage/format";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";

/**
 * How the Statistics screen speaks of money: a cost figure, and the note
 * on where the figures come from. Every view of money asks here; none
 * phrases it itself.
 */

/** What a sum cost, or one class of it: "—" when none of it has a price —
 * that must never read as "free" — and a "+" where some has none, which the
 * coverage note explains. */
export function partCost({ costUsd, unpriced }: Pick<UsagePart, "costUsd" | "unpriced">): string {
  if (costUsd === null) return "—";
  return `${formatUsd(costUsd, { approx: true })}${unpriced > 0 ? "+" : ""}`;
}

const COST_SOURCE =
  "Costs are estimated from each model maker's list price at the time of the call (models.dev), not subscription charges.";

/** What the note on costs takes of a sum. */
export type CoveredSum = Pick<UsageSum, "all" | "approximate">;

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
    notes.push(
      `${formatShare(all.unpriced / all.tokens)} of tokens ran on models without a known price and are not counted; a sum marked “+” leaves them out.`,
    );
  }
  return notes.join(" ");
}
