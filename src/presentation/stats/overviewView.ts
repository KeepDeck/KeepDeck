import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageGrouping } from "../../ipc/generated/usage/UsageGrouping";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import { formatTokens } from "../usage/format";
import { seriesColorFor } from "../usagePalette";
import { comparisonView, noUsageLine, noUsageWords } from "./comparisonWords";
import { partCost } from "./statsCost";
import { NOTHING_USED, nothingToDraw, sumAmount, type ChangeView } from "./statsMeasures";
import { groupModelNames, type GroupName } from "./statsNames";
import { groupsOf, menuOf, shortList, totalsOf, type Answered } from "./usageQuestions";
import { groupId } from "./usageGroups";
import { wholeName, workspaceNames, type DeckWorkspace } from "./workspaceNames";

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

/** The figure with the ONE comparison on the screen. */
export interface HeadlineView extends CellView {
  change: ChangeView | null;
  /** What the change is against, or why there is none, for the hover. */
  compared: string | null;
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
  dimension: UsageGrouping;
  rows: TopListRowView[];
}

export interface OverviewView {
  /** The band's accessible name. */
  label: string;
  /** All of it in the reader's measure, the cache reads too. */
  headline: HeadlineView;
  /** What it is made of. */
  parts: CellView[];
  /** Said in place of the bars when there is nothing to draw: no usage in
   * the period, or — in money — none a price covers. The card keeps its
   * height. */
  chartNote: string | null;
  /** Each agent's amount over the period, for the chart's legend. */
  legend: { agent: string; color: string; amount: string }[];
  lists: TopListView[];
  /** What shows where the chart could not be loaded. */
  chartError: string;
}

/** What the headline is called in each measure. */
const HEADLINES: Record<UsageMeasure, string> = { spend: "Spent", tokens: "All tokens" };

/** Null where one of the answers it is made of is missing. Every word goes by
 * what the answer was asked, for the reader may have picked something else
 * since. */
export function overviewView(
  reply: UsageReply,
  { deck, colors }: { deck: readonly DeckWorkspace[]; colors: ReadonlyMap<string, string> },
): OverviewView | null {
  const [totals, agents, models] = [totalsOf(reply), groupsOf(reply, "agent"), groupsOf(reply, "model")];
  if (totals === null || agents === null || models === null) return null;
  const { measure, span } = totals.question;
  const { sum } = totals.found;
  const empty = totals.used ? null : noUsageLine(span);
  const workspaces = groupsOf(reply, "workspace");
  const names = workspaceNames(menuOf(reply)?.found.workspaces.map((line) => line.workspace) ?? [], deck, totals.last);
  const list = { empty, measure };
  return {
    label: "Summary",
    headline: headlineView(totals),
    parts: partViews(sum, measure, totals.used),
    chartNote: nothingToDraw(empty, sum.all.costUsd !== null, measure),
    legend: agents.found.groups
      .map((group) => ({ agent: agentOf(group), sum: group.sum }))
      .sort((left, right) => (left.agent < right.agent ? -1 : 1))
      .map(({ agent, sum }) => ({ agent, color: seriesColorFor(colors, agent), amount: sumAmount(sum, measure) })),
    lists: [
      workspaces === null
        ? topList("Agents", "agent", agents, (group) => ({ name: agentOf(group), source: null }), list)
        : topList("Workspaces", "workspace", workspaces, (group) => names.get(groupId(group.of)) ?? { name: groupId(group.of), source: null }, list),
      topList("Models", "model", models, groupModelNames(shortList(models.found)), list),
    ],
    chartError: "The chart could not be loaded.",
  };
}

function headlineView({ question: { span, measure }, found: { sum, comparisonOfAll }, used }: Answered<"totals">): HeadlineView {
  const label = HEADLINES[measure];
  if (!used) return { label, value: NOTHING_USED[measure], caption: noUsageWords(span), change: null, compared: null };
  const { change, caption: compared } = comparisonOfAll === null ? { change: null, caption: null } : comparisonView(comparisonOfAll, span, measure);
  if (measure === "tokens") {
    // The amount the chart, the lists and the other tabs count.
    return { label, value: formatTokens(sum.all.tokens), caption: `${formatTokens(sum.tokens)} without cache reads`, change, compared };
  }
  const caption = sum.all.costUsd === null ? "no model here has a known price" : tokensOf(sum.all);
  return { label, value: partCost(sum.all), caption, change, compared };
}

/** The whole input, what it is made of, and the output. */
function partViews({ wholeInput, classes }: UsageSum, measure: UsageMeasure, used: boolean): CellView[] {
  const parts: [string, UsagePart][] = [
    ["Total input", wholeInput],
    ["Input", classes.input],
    ["Cache writes", classes.cacheWrites],
    ["Cache reads", classes.cacheReads],
    ["Output", classes.output],
  ];
  return parts.map(([label, part]) => {
    if (!used) return { label, value: NOTHING_USED[measure], caption: null };
    if (measure === "spend") return { label, value: partCost(part), caption: tokensOf(part) };
    return { label, value: formatTokens(part.tokens), caption: part.tokens > 0 ? partCost(part) : null };
  });
}

function tokensOf(part: UsagePart): string {
  return `${formatTokens(part.tokens)} tokens`;
}

/** The agent of a group by agent. */
function agentOf(group: UsageGroup): string {
  return group.of.kind === "agent" ? group.of.agent : "";
}

function topList(
  title: string,
  dimension: UsageGrouping,
  { found }: Answered<"groups">,
  nameOf: (group: UsageGroup) => GroupName,
  { empty, measure }: { empty: string | null; measure: UsageMeasure },
): TopListView {
  const rows = shortList(found).map((group): TopListRowView => {
    const name = nameOf(group);
    return { key: groupId(group.of), ...name, title: wholeName(name), amount: sumAmount(group.sum, measure), folded: false };
  });
  const { rest } = found;
  if (rest !== null) {
    const name = `${rest.groups} more`;
    rows.push({ key: "\0more", name, source: null, title: name, amount: sumAmount(rest.sum, measure), folded: true });
  }
  return { title, empty, link: "Breakdown →", dimension, rows };
}
