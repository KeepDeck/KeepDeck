import type { TokenClasses } from "../../ipc/generated/usage/TokenClasses";
import type { UsageAnswer } from "../../ipc/generated/usage/UsageAnswer";
import type { UsageFound } from "../../ipc/generated/usage/UsageFound";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";
import type { UsageQuestion } from "../../ipc/generated/usage/UsageQuestion";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";

/**
 * Answers as the core tells them, for tests of what the page makes of them.
 */

type ByClass = Partial<TokenClasses<number>>;

/** Tokens without a price have no cost, and no tokens cost nothing. */
const part = (tokens: number, costUsd: number, unpriced: number): UsagePart => ({
  tokens,
  costUsd: tokens > 0 && unpriced >= tokens ? null : costUsd,
  unpriced,
});

/** What `tokens` add up to. None of them has a price unless `costs` gives
 * the classes theirs; `unpriced` is then how many still have none. */
export function sumOf(
  tokens: ByClass,
  over: { costs?: ByClass; unpriced?: ByClass; sessions?: number; approximate?: boolean } = {},
): UsageSum {
  const { costs, unpriced = costs ? {} : tokens, sessions = 1, approximate = false } = over;
  const of = (name: keyof ByClass) => part(tokens[name] ?? 0, costs?.[name] ?? 0, unpriced[name] ?? 0);
  const total = (of: ByClass = {}) => (of.input ?? 0) + (of.output ?? 0) + (of.cacheWrites ?? 0) + (of.cacheReads ?? 0);
  const all = part(total(tokens), total(costs), total(unpriced));
  return {
    classes: { input: of("input"), output: of("output"), cacheWrites: of("cacheWrites"), cacheReads: of("cacheReads") },
    tokens: all.tokens - (tokens.cacheReads ?? 0),
    all,
    savedUsd: all.costUsd === null ? null : 0,
    approximate,
    sessions,
  };
}

/** An answer over the seven days to 22 Dec 2026, with usage in them. */
export function answerOf(question: UsageQuestion, found: UsageFound, over: Partial<UsageAnswer> = {}): UsageAnswer {
  return { question, week: null, first: "2026-12-16", last: "2026-12-22", used: true, found, ...over };
}

export function replyOf(answers: UsageAnswer[], over: Partial<UsageReply> = {}): UsageReply {
  return { rev: 1, now: Date.UTC(2026, 11, 22, 12), holdsUntil: Date.UTC(2026, 11, 23), ledgerSince: "2026-02-02", heldBack: 0, answers, ...over };
}
