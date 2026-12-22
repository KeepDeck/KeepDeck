import type { StatsDimension } from "../../domain/usage/stats/dimensions";
import type { UsageComparison } from "../../ipc/generated/usage/UsageComparison";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import { formatDays } from "../format";
import { formatTokens } from "../usage/format";
import { seriesColorFor } from "../usagePalette";
import { comparisonView, noUsageWords, type ComparedView } from "./comparisonWords";
import { partCost, sumCoverage } from "./statsCost";
import { nothingToDraw, sumAmount, type ChangeView } from "./statsMeasures";
import { groupModelNames, type GroupName } from "./statsNames";
import { groupsOf, menuOf, shortList, totalsOf, type Answered } from "./usageQuestions";
import { wholeName, workspaceKey, workspaceNames, type DeckWorkspace } from "./workspaceNames";

/**
 * The Overview tab, settled: how much and of what, how it went over the
 * period, where and on what, how close the limits are (limitsGlanceView).
 * It says what the core answered and adds nothing up.
 */

/** One figure of the band. */
export interface CellView {
  label: string;
  value: string;
  /** In the small text under it; none while the period holds no usage. */
  caption: string | null;
}

export interface TopListRowView extends GroupName {
  key: string;
  /** The whole name, source included, for a name the cell cuts short. */
  title: string;
  amount: string;
  /** The closing "N more" row — quieter. */
  folded: boolean;
}

export interface TopListView {
  title: string;
  /** Said in place of the rows when the period holds no usage. */
  empty: string | null;
  /** The door to the same groups in Breakdown. */
  link: string;
  dimension: StatsDimension;
  rows: TopListRowView[];
}

export interface OverviewView {
  /** The band's accessible name. */
  label: string;
  /** All of it in the reader's measure — the ONE comparison on the screen. */
  headline: CellView & { change: ChangeView | null };
  /** What it is made of. */
  parts: CellView[];
  /** Said in place of the bars when there is nothing to draw: no usage in
   * the period, or — in money — none a price covers. The card keeps its
   * height. */
  chartNote: string | null;
  /** Each agent's amount over the period, for the chart's legend. */
  legend: { agent: string; color: string; amount: string }[];
  lists: TopListView[];
  coverage: string;
  /** What shows where the chart could not be loaded. */
  chartError: string;
}

/** What Overview's numbers cover, and how many sessions used it: of one
 * answer with them, so that a new pick never stands beside an old number.
 * Null while there is no such answer. */
export function overviewRange(reply: UsageReply | null): string | null {
  const totals = totalsOf(reply);
  if (totals === null) return null;
  const { first, last, used } = totals;
  const { span } = totals.question;
  const days = span.kind === "all" ? "All time" : `${span.kind === "today" ? "Today, " : ""}${formatDays(first, last, "–", last)}`;
  if (!used) return days;
  const { sessions } = totals.found.sum;
  return `${days} · ${sessions.toLocaleString("en-US")} ${sessions === 1 ? "session" : "sessions"}`;
}

/** What the headline is called in each measure. */
const HEADLINES: Record<UsageMeasure, string> = { spend: "Spent", tokens: "Tokens" };

/** What stands for each figure of a period without usage. */
const NOTHING: Record<UsageMeasure, string> = { spend: "—", tokens: "0" };

const TOKENS_NOTE = "Tokens count input, output and cache writes.";

/** Null while the answer is not Overview's: it then still answers another
 * tab. Every word goes by what the answer was asked, for the reader may have
 * picked something else since. */
export function overviewView(
  reply: UsageReply,
  { deck, colors }: { deck: readonly DeckWorkspace[]; colors: ReadonlyMap<string, string> },
): OverviewView | null {
  const [totals, agents, models] = [totalsOf(reply), groupsOf(reply, "agent"), groupsOf(reply, "model")];
  if (totals === null || agents === null || models === null) return null;
  const { measure, span } = totals.question;
  const { sum, comparison } = totals.found;
  const noUsage = noUsageWords(span);
  const empty = totals.used ? null : noUsage.replace(/^n/, "N");
  const workspaces = groupsOf(reply, "workspace");
  const names = workspaceNames(menuOf(reply)?.found.workspaces.map((line) => line.workspace) ?? [], deck, totals.last);
  const list = { empty, measure };
  return {
    label: "Summary",
    headline: totals.used
      ? { label: HEADLINES[measure], value: sumAmount(sum, measure), ...headlineWords(comparison, sum, totals.question) }
      : { label: HEADLINES[measure], value: NOTHING[measure], caption: noUsage, change: null },
    parts: partViews(sum, measure, totals.used),
    chartNote: nothingToDraw(empty, sum.all.costUsd !== null, measure),
    legend: agents.found.groups
      .map((group) => ({ agent: agentOf(group), sum: group.sum }))
      .sort((left, right) => (left.agent < right.agent ? -1 : 1))
      .map(({ agent, sum }) => ({ agent, color: seriesColorFor(colors, agent), amount: sumAmount(sum, measure) })),
    lists: [
      workspaces === null
        ? topList("Agents", "agent", agents, (group) => ({ name: agentOf(group), source: null }), list)
        : topList("Workspaces", "workspace", workspaces, (group) => names.get(keyOf(group)) ?? { name: keyOf(group), source: null }, list),
      topList("Models", "model", models, groupModelNames(shortList(models.found)), list),
    ],
    coverage: measure === "spend" ? sumCoverage(sum) : TOKENS_NOTE,
    chartError: "The chart could not be loaded.",
  };
}

function headlineWords(comparison: UsageComparison | null, sum: UsageSum, { span, measure }: Answered<"totals">["question"]): ComparedView {
  if (measure === "spend" && sum.all.costUsd === null) return { change: null, caption: "no model here has a known price" };
  return comparison === null ? { change: null, caption: "" } : comparisonView(comparison, span, measure);
}

function partViews({ classes }: UsageSum, measure: UsageMeasure, used: boolean): CellView[] {
  const parts: [string, UsagePart, string | null][] = [
    ["Input", classes.input, null],
    ["Output", classes.output, null],
    ["Cache writes", classes.cacheWrites, null],
    // Read back every turn: most of all tokens, and none of the work.
    ["Cache reads", classes.cacheReads, "not in Tokens"],
  ];
  return parts.map(([label, part, aside]) => {
    if (!used) return { label, value: NOTHING[measure], caption: null };
    const tokens = formatTokens(part.tokens);
    if (measure === "spend") return { label, value: partCost(part), caption: `${tokens} tokens` };
    const said = [part.tokens > 0 ? partCost(part) : null, aside].filter((words) => words !== null);
    return { label, value: tokens, caption: said.length === 0 ? null : said.join(" · ") };
  });
}

/** One text per group, for a list's key. */
function keyOf({ of }: UsageGroup): string {
  switch (of.kind) {
    case "workspace":
      return workspaceKey(of.identity);
    case "agent":
      return of.agent;
    case "model":
      return JSON.stringify([of.identity.provider, of.identity.id]);
    case "unknownModel":
      return "";
  }
}

/** The agent of a group by agent. */
function agentOf(group: UsageGroup): string {
  return group.of.kind === "agent" ? group.of.agent : "";
}

function topList(
  title: string,
  dimension: StatsDimension,
  { found }: Answered<"groups">,
  nameOf: (group: UsageGroup) => GroupName,
  { empty, measure }: { empty: string | null; measure: UsageMeasure },
): TopListView {
  const rows = shortList(found).map((group): TopListRowView => {
    const name = nameOf(group);
    return { key: keyOf(group), ...name, title: wholeName(name), amount: sumAmount(group.sum, measure), folded: false };
  });
  const { rest } = found;
  if (rest !== null) {
    const name = `${rest.groups} more`;
    rows.push({ key: "\0more", name, source: null, title: name, amount: sumAmount(rest.sum, measure), folded: true });
  }
  return { title, empty, link: "Breakdown →", dimension, rows };
}
