import type { UsageAward } from "../../ipc/generated/usage/UsageAward";
import type { UsageAwards } from "../../ipc/generated/usage/UsageAwards";
import type { UsageLadder } from "../../ipc/generated/usage/UsageLadder";
import type { UsageMetric } from "../../ipc/generated/usage/UsageMetric";
import type { UsageRarity } from "../../ipc/generated/usage/UsageRarity";

/**
 * How the awards stand as the core tells it, for tests of what the page makes
 * of it: some of the ladders there are.
 */

type Step = [threshold: number, rarity: UsageRarity, repeat?: number];

const LADDERS: [UsageMetric, Step[]][] = [
  ["tokens", [[1e6, "common"], [2.5e7, "uncommon"], [1.5e8, "rare"], [5e8, "epic"], [2e9, "legendary"], [2e10, "legendary", 2], [2e11, "legendary", 3]]],
  ["sessions", [[1, "common"], [5, "uncommon"], [25, "rare"]]],
  ["spendUsd", [[10, "common"], [100, "uncommon"]]],
  ["dayTokens", [[1e6, "common"], [1e7, "uncommon"], [1e8, "epic"], [1e9, "legendary"]]],
  ["sessionTokens", [[1e7, "rare"], [1e8, "epic"], [1e9, "legendary"]]],
];

/** The ladders that count tokens of every kind. */
const EVERY_TOKEN: readonly UsageMetric[] = ["tokens", "dayTokens", "sessionTokens"];

export const WON_AT = Date.parse("2026-07-22T12:00:00.000Z");

/** One award, by what it is for. */
export function awardOf(metric: UsageMetric, threshold: number, over: Partial<UsageAward> = {}): UsageAward {
  return { id: `${metric}-${threshold}`, metric, threshold, rarity: "common", repeat: null, ...over };
}

/** The awards of a ledger with these values, 0 where none is given: each step
 * reached is won, at `WON_AT` unless `at` says when. One that `at` names is
 * won also where the value does not reach it. */
export function awardsTold(values: Partial<Record<UsageMetric, number>> = {}, { at = {}, cacheReads = 0 }: { at?: Record<string, number | null>; cacheReads?: number } = {}): UsageAwards {
  const ladders = LADDERS.map(([metric, steps]): UsageLadder => {
    const value = values[metric] ?? 0;
    let isNext = true;
    const tiers = steps.map(([threshold, rarity, repeat = null]): UsageLadder["tiers"][number] => {
      const award = awardOf(metric, threshold, { rarity, repeat });
      const when = award.id in at ? at[award.id] : value >= threshold ? WON_AT : undefined;
      if (when !== undefined) return { award, stands: { kind: "won", at: when } };
      const kind = isNext ? "next" : "later";
      isNext = false;
      return { award, stands: { kind } };
    });
    return { metric, value, cacheReads: EVERY_TOKEN.includes(metric) ? cacheReads : null, tiers };
  });
  const next = ladders.flatMap(({ value, tiers }) => tiers.filter(({ stands }) => stands.kind === "next").map(({ award }) => ({ id: award.id, share: value / award.threshold })));
  return { ladders, nearest: next.sort((left, right) => right.share - left.share).map(({ id }) => id) };
}
