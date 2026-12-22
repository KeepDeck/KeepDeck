import type { StatsMeasure } from "../../domain/usage/stats/measure";
import type { StatsPeriod } from "../../domain/usage/stats/period";
import type { StatsTab } from "../../domain/usage/statsTabs";
import type { UsageAnswer } from "../../ipc/generated/usage/UsageAnswer";
import type { UsageFound } from "../../ipc/generated/usage/UsageFound";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageGrouping } from "../../ipc/generated/usage/UsageGrouping";
import type { UsagePeriod } from "../../ipc/generated/usage/UsagePeriod";
import type { UsageQuestion } from "../../ipc/generated/usage/UsageQuestion";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { WorkspaceIdentity } from "../../ipc/generated/usage/WorkspaceIdentity";
import { TAB_SPECS } from "./statsTabs";

/**
 * What a tab of Statistics asks the core for, and which answer is whose.
 */

export function spanOf(period: StatsPeriod): UsagePeriod {
  if (period === "all") return { kind: "all" };
  return period === 1 ? { kind: "today" } : { kind: "last", days: period };
}

/** How many groups a short list names before it tells the rest as one. */
const LIST_TOP = 3;

interface Picked {
  period: StatsPeriod;
  workspace: WorkspaceIdentity | null;
  measure: StatsMeasure;
}

/** Everything the tab shows of the figures, asked together. A tab that
 * narrows to a workspace asks for the menu too while it is shut: it would
 * open empty otherwise. */
export function tabQuestions(tab: StatsTab, picked: Picked): UsageQuestion[] {
  const menu: UsageQuestion = { kind: "menu", span: spanOf(picked.period), measure: picked.measure };
  if (tab === "overview") return [...overviewQuestions(picked), menu];
  return TAB_SPECS[tab].scoped === true ? [menu] : [];
}

/** Each grouping once: the legend of the chart names every agent, and inside
 * one workspace, where a list of workspaces would only repeat the pick, the
 * list of agents reads the same answer. */
function overviewQuestions({ period, workspace: scope, measure }: Picked): UsageQuestion[] {
  const of = { span: spanOf(period), scope, measure };
  const groups = { kind: "groups", within: null, compare: false, ...of } as const;
  const top = { kind: "top", n: LIST_TOP } as const;
  return [
    { kind: "totals", ...of, compare: true },
    ...(scope === null
      ? ([{ ...groups, by: "workspace", list: top }, { ...groups, by: "agent", list: { kind: "every" } }] as const)
      : ([{ ...groups, by: "agent", list: { kind: "everyAndTop", n: LIST_TOP } }] as const)),
    { ...groups, by: "model", list: top },
    { kind: "timeline", step: period === 1 ? "hour" : "day", ...of },
  ];
}

/** The groups a short list names: those before the rest, or all when there
 * is none. */
export function shortList({ groups, rest }: Answered<"groups">["found"]): UsageGroup[] {
  return rest === null ? groups : groups.slice(0, LIST_TOP);
}

/** An answer of one kind, with what it found. */
export type Answered<K extends UsageFound["kind"]> = Omit<UsageAnswer, "found"> & { found: Extract<UsageFound, { kind: K }> };

export function totalsOf(reply: UsageReply | null): Answered<"totals"> | null {
  return reply?.answers.find((answer): answer is Answered<"totals"> => answer.found.kind === "totals") ?? null;
}

export function timelineOf(reply: UsageReply | null): Answered<"timeline"> | null {
  return reply?.answers.find((answer): answer is Answered<"timeline"> => answer.found.kind === "timeline") ?? null;
}

/** The groups of all that was used, not of what one group did. */
export function groupsOf(reply: UsageReply | null, by: UsageGrouping): Answered<"groups"> | null {
  const isIt = (answer: UsageAnswer): answer is Answered<"groups"> =>
    answer.found.kind === "groups" && answer.question.kind === "groups" && answer.question.by === by && answer.question.within === null;
  return reply?.answers.find(isIt) ?? null;
}

/** The workspaces to choose from. */
export function menuOf(reply: UsageReply | null): Answered<"menu"> | null {
  return reply?.answers.find((answer): answer is Answered<"menu"> => answer.found.kind === "menu") ?? null;
}
