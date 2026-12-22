import { formatUsd } from "../usage/format";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";

/** How the Statistics screen speaks of money: what a sum cost, or one class of
 * it. "—" when none of it has a price — that must never read as "free" — and
 * a "+" where some has none, which the figure leaves out. */
export function partCost({ costUsd, unpriced }: Pick<UsagePart, "costUsd" | "unpriced">): string {
  if (costUsd === null) return "—";
  return `${formatUsd(costUsd, { approx: true })}${unpriced > 0 ? "+" : ""}`;
}
