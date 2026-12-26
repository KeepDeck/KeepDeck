import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsageStep } from "../../ipc/generated/usage/UsageStep";
import type { UsageStepLength } from "../../ipc/generated/usage/UsageStepLength";
import { formatToldStep } from "../format";
import { formatTokens, formatUsd } from "../usage/format";
import { seriesColorFor } from "../usagePalette";
import { partCost } from "./statsCost";
import { cursorStep } from "./cursorStep";
import { formatAmount, usedAmount } from "./statsMeasures";
import { dayOpens } from "./statsPeriods";
import type { Answered } from "./usageQuestions";

/**
 * The usage-over-time chart, settled: its title, each bar's value in the
 * measure it was asked in, and what the hover card says about a step.
 * The component wires these into the chart library and decides nothing.
 */

/** Exhaustive by construction: a new measure or step fails to compile until
 * it names its title. */
const TITLES: Record<UsageMeasure, Record<UsageStepLength, string>> = {
  spend: { hour: "Spend per hour", day: "Spend per day" },
  tokens: { hour: "Tokens per hour", day: "Tokens per day" },
};

/** A step and the text that is its place on the axis: an hour the clock
 * showed twice is two steps of one label. */
export interface ChartStep {
  key: string;
  step: UsageStep;
  /** What a press on it opens is called: its day, with what was used on it.
   * None for an hour, and for a day before the first record. */
  door: string | null;
}

export interface UsageChartView {
  title: string;
  measure: UsageMeasure;
  /** Mutable as the chart library types its data; never written. */
  steps: ChartStep[];
  /** Agents with an amount in the steps, in a FIXED alphabetical order —
   * a period switch must not re-stack the bars. */
  agents: readonly string[];
  tick(key: string): string;
  /** A value-axis label. */
  axis(value: number): string;
  color(agent: string): string;
}

/** The chart over a span's steps. A span with nothing to draw — no usage, or
 * none a price covers in money — is the Overview's to say in words, in place
 * of the bars (overviewView's `chartNote`); a money step with unpriced usage
 * among priced ones says so in its hover card. `since`: the first day on
 * record. */
export function usageChartView({ question, found }: Answered<"timeline">, colors: ReadonlyMap<string, string>, since: string | null): UsageChartView {
  const { measure } = question;
  const steps = found.steps.map((step) => ({ key: keyOf(step), step, door: doorOf(step, measure, since) }));
  const ticks = new Map(steps.map(({ key, step }) => [key, formatToldStep(step.day, step.hour?.hour ?? null)]));
  const agents = found.steps.flatMap((step) => step.agents.filter(({ amount }) => amount !== null).map(({ agent }) => agent));
  return {
    title: TITLES[measure][question.kind === "timeline" ? question.step : "day"],
    measure,
    steps,
    agents: [...new Set(agents)].sort(),
    tick: (key) => ticks.get(key) ?? "",
    axis: (value) => (measure === "spend" ? formatUsd(value) : formatTokens(value)),
    color: (agent) => seriesColorFor(colors, agent),
  };
}

function keyOf({ day, hour }: UsageStep): string {
  return hour === null ? day : `${day} ${hour.hour}${hour.again ? " again" : ""}`;
}

function doorOf({ day, hour, sum }: UsageStep, measure: UsageMeasure, since: string | null): string | null {
  if (hour !== null || !dayOpens(day, since)) return null;
  return `${formatToldStep(day, null, "long")}: ${usedAmount(sum, measure)}`;
}

/** The bar a key goes to from the one at `at` of `count` that open. */
export function barStep(key: string, at: number, count: number): number | null {
  const last = count - 1;
  return cursorStep(key, { first: 0, last }, { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: last });
}

/** An agent's bar in a step: its amount, or none. */
export function stepValue({ step }: ChartStep, agent: string): number {
  return step.agents.find((used) => used.agent === agent)?.amount ?? 0;
}

export interface UsageTipView {
  heading: string;
  rows: { agent: string; color: string; amount: string }[];
  /** Usage in a money step that no price covers — said, never drawn as $0. */
  unpriced: string | null;
  /** What was read back from the cache: beside the tokens, a part of the
   * money, and in no bar of its own. */
  cacheReads: { label: string; amount: string } | null;
}

/** The hover card for the step at `key`: every agent's amount in the chart's
 * fixed order, and what the bars do not say. None while nothing is hovered or
 * the step holds nothing at all. */
export function usageTipView(view: UsageChartView, active: boolean, key: unknown): UsageTipView | null {
  if (!active) return null;
  const step = view.steps.find((candidate) => candidate.key === key)?.step;
  if (step === undefined || step.agents.length === 0) return null;
  const { all, classes } = step.sum;
  const spend = view.measure === "spend";
  return {
    heading: `${formatToldStep(step.day, step.hour?.hour ?? null, "long")}${step.hour?.again === true ? " again" : ""}`,
    rows: step.agents.flatMap(({ agent, amount }) =>
      amount === null ? [] : [{ agent, color: view.color(agent), amount: amount === 0 && !spend ? "0 tokens" : formatAmount(amount, view.measure) }],
    ),
    unpriced: spend && all.unpriced > 0 ? `${formatTokens(all.unpriced)} tokens without a known price` : null,
    cacheReads: cacheReadsView(classes.cacheReads, spend),
  };
}

function cacheReadsView(part: UsageStep["sum"]["all"], spend: boolean): UsageTipView["cacheReads"] {
  if (part.tokens === 0) return null;
  if (!spend) return { label: "Cache reads", amount: formatTokens(part.tokens) };
  return part.costUsd === null ? null : { label: "of it cache reads", amount: partCost(part) };
}
