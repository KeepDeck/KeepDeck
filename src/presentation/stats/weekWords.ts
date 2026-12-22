import type { UsageBusiestDay } from "../../ipc/generated/usage/UsageBusiestDay";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsagePeriod } from "../../ipc/generated/usage/UsagePeriod";
import { formatToldStep } from "../format";
import { formatShare, formatTokens, formatUsd } from "../usage/format";
import { comparisonView, type ComparedView } from "./comparisonWords";
import { sumAmount } from "./statsMeasures";
import type { Answered } from "./usageQuestions";

/**
 * What the Weekly tab and the weekly digest both say of a week, each sentence
 * once, over the core's answer: how much it was and against what, the model
 * that led it and what came out, in how many sessions. Which of them to say
 * where is theirs.
 */

/** The words that change with the measure. Exhaustive: a new measure names
 * its own or fails to compile. */
const WORDS: Record<UsageMeasure, { share: string; day: string }> = {
  spend: { share: "of the spend", day: "the costliest day" },
  tokens: { share: "of the tokens", day: "the busiest day" },
};

/** The week as it is spoken of: this one while it runs, by whatever date it
 * was asked for. */
export function weekSpoken({ question, week }: Answered<"totals">): UsagePeriod {
  return week !== null && !week.over ? { kind: "week", of: null } : question.span;
}

/** "Nov 2 – Nov 8": its first day and its last. */
export function weekDays(first: string, last: string): string {
  return `${formatToldStep(first, null)} – ${formatToldStep(last, null)}`;
}

/** The week against the one before, or why not. */
export function weekCompared(totals: Answered<"totals">): ComparedView {
  const { comparison } = totals.found;
  return comparison === null ? { change: null, caption: "" } : comparisonView(comparison, weekSpoken(totals), totals.question.measure);
}

/** What it cost, where no note explains a "+": in words what that stands
 * for. */
export function spentSentence(totals: Answered<"totals">): string {
  const { costUsd, unpriced } = totals.found.sum.all;
  if (costUsd === null) return "Usage on models without a known price only.";
  const { change, caption } = weekCompared(totals);
  const more = unpriced > 0 ? ", plus usage on models without a known price" : "";
  return `${formatUsd(costUsd, { approx: true })} spent${more}${change === null ? "" : ` (${change.text} ${caption})`}.`;
}

/** The leading model's share, and what the whole week put out, which is not
 * the model's. Neither unless the first group is a known model with an
 * amount: there would be nothing to lead with. */
export function leadingSentences(totals: Answered<"totals">, models: Answered<"groups">): string | null {
  const [first] = models.found.groups;
  if (first?.of.kind !== "model" || first.share === null || first.share <= 0) return null;
  const output = formatTokens(totals.found.sum.classes.output.tokens);
  return `${first.of.name} ran ${formatShare(first.share)} ${WORDS[models.question.measure].share}. The week's output was ${output} tokens, reasoning included.`;
}

/** In how many sessions, and which day had the most of it where that is
 * known. */
export function sessionsSentence({ question: { measure }, found }: Answered<"totals">, busiest: UsageBusiestDay | null = null): string {
  const { sessions } = found.sum;
  const day = busiest === null ? "" : `; ${WORDS[measure].day} was ${formatToldStep(busiest.day, null, "long")} (${sumAmount(busiest.sum, measure)})`;
  return `${sessions} ${sessions === 1 ? "session" : "sessions"} with usage${day}.`;
}
