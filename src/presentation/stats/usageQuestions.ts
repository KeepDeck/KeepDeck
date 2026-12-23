import type { StatsTab } from "../../domain/usage/statsTabs";
import type { UsageAnswer } from "../../ipc/generated/usage/UsageAnswer";
import type { UsageFound } from "../../ipc/generated/usage/UsageFound";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageGroupKey } from "../../ipc/generated/usage/UsageGroupKey";
import type { UsageGrouping } from "../../ipc/generated/usage/UsageGrouping";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsagePeriod } from "../../ipc/generated/usage/UsagePeriod";
import type { UsageQuestion } from "../../ipc/generated/usage/UsageQuestion";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { UsageStepLength } from "../../ipc/generated/usage/UsageStepLength";
import type { WorkspaceIdentity } from "../../ipc/generated/usage/WorkspaceIdentity";
import { localDayFromOrdinal, localDayName } from "./calendar";
import { isPreset, type StatsPeriod } from "./statsPeriods";
import { TAB_SPECS } from "./statsTabs";
import { groupingOf } from "./usageGroups";

/**
 * What a tab of Statistics asks the core for, and which answer is whose.
 */

export function spanOf(period: StatsPeriod): UsagePeriod {
  if (!isPreset(period)) return { kind: "days", first: localDayName(period.first), last: localDayName(period.last) };
  if (period === "all") return { kind: "all" };
  return period === 1 ? { kind: "today" } : { kind: "last", days: period };
}

/** A single day goes by the hour, and more of them by the day. */
function stepOf(period: StatsPeriod): UsageStepLength {
  return period === 1 || (!isPreset(period) && period.first === period.last) ? "hour" : "day";
}

/** How many groups a short list names before it tells the rest as one. */
const LIST_TOP = 3;

/** How many weeks the calendar of Weekly shows, this one the last. */
export const CALENDAR_WEEKS = 18;

export interface Picked {
  period: StatsPeriod;
  workspace: WorkspaceIdentity | null;
  measure: UsageMeasure;
  /** How Breakdown groups. */
  dimension: UsageGrouping;
  /** The group opened there. It stays the pick while another grouping is on
   * show, and is open again with its own. */
  opened: UsageGroupKey | null;
  /** The week Weekly reports, by its Monday's day ordinal; null is this
   * one. */
  week: number | null;
}

/** What Breakdown can group by. Inside one workspace a group per workspace
 * would only repeat the pick. */
export function groupingsIn(workspace: WorkspaceIdentity | null): readonly UsageGrouping[] {
  return workspace === null ? GROUPINGS : GROUPINGS.filter((by) => by !== "workspace");
}

const GROUPINGS: readonly UsageGrouping[] = ["workspace", "team", "agent", "model", "session"];

/** What it then groups by: the pick, or where that is not on offer the
 * sessions themselves. */
export function groupingIn(workspace: WorkspaceIdentity | null, picked: UsageGrouping): UsageGrouping {
  return groupingsIn(workspace).includes(picked) ? picked : "session";
}

/** Everything the tab shows of the figures, asked together. A tab that
 * narrows to a workspace asks for the menu too while it is shut: it would
 * open empty otherwise. */
export function tabQuestions(tab: StatsTab, picked: Picked): UsageQuestion[] {
  const menu: UsageQuestion = { kind: "menu", span: spanOf(picked.period), measure: picked.measure };
  if (tab === "overview") return [...overviewQuestions(picked), menu];
  if (tab === "breakdown") return [...breakdownQuestions(picked), menu];
  if (tab === "weekly") return weeklyQuestions(picked);
  if (tab === "achievements") return [{ kind: "awards" }];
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
    { kind: "timeline", step: stepOf(period), ...of },
  ];
}

/** The table's groups, and the sessions of the opened one beside them: of one
 * reply, so that they add up. The totals are for the notes under it. */
function breakdownQuestions({ period, workspace: scope, measure, dimension, opened }: Picked): UsageQuestion[] {
  const of = { span: spanOf(period), scope, measure };
  const by = groupingIn(scope, dimension);
  const list = { kind: "every" } as const;
  return [
    { kind: "totals", ...of, compare: false },
    { kind: "groups", by, within: null, ...of, list, compare: true },
    ...(opened !== null && groupingOf(opened) === by ? ([{ kind: "groups", by: "session", within: opened, ...of, list, compare: false }] as const) : []),
  ];
}

/** A week and the calendar it sits in, of one reply, so that they agree. Of
 * every workspace, whichever is picked. How near the next badges are is about
 * now: a past week does not ask it. */
function weeklyQuestions({ week, measure }: Picked): UsageQuestion[] {
  const monday = week === null ? null : localDayFromOrdinal(week);
  const span = { kind: "week", of: monday === null ? null : localDayName(monday) } as const;
  const groups = { kind: "groups", within: null, span, scope: null, measure, list: { kind: "top", n: LIST_TOP }, compare: false } as const;
  return [
    { kind: "totals", span, scope: null, measure, compare: true },
    { ...groups, by: "model" },
    { ...groups, by: "team" },
    { kind: "rhythm", span, measure },
    { kind: "timeline", step: "day", span: { kind: "weeks", count: CALENDAR_WEEKS }, scope: null, measure },
    ...(monday === null ? ([{ kind: "awards" }] as const) : []),
  ];
}

/** The groups a short list names: those before the rest, or all when there
 * is none. */
export function shortList({ groups, rest }: Answered<"groups">["found"]): UsageGroup[] {
  return rest === null ? groups : groups.slice(0, LIST_TOP);
}

/** An answer of one kind, with what it found. */
export type Answered<K extends UsageFound["kind"]> = Omit<UsageAnswer, "found" | "question"> & {
  question: Extract<UsageQuestion, { kind: K }>;
  found: Extract<UsageFound, { kind: K }>;
};

/** What answers are looked for in: a reply, or those that come without one. */
type Answers = Pick<UsageReply, "answers">;

export function totalsOf(reply: Answers | null): Answered<"totals"> | null {
  return reply?.answers.find((answer): answer is Answered<"totals"> => answer.found.kind === "totals") ?? null;
}

export function timelineOf(reply: UsageReply | null): Answered<"timeline"> | null {
  return reply?.answers.find((answer): answer is Answered<"timeline"> => answer.found.kind === "timeline") ?? null;
}

/** Only Weekly asks for one. */
export function rhythmOf(reply: UsageReply | null): Answered<"rhythm"> | null {
  return reply?.answers.find((answer): answer is Answered<"rhythm"> => answer.found.kind === "rhythm") ?? null;
}

/** On how many days in a row, up to now, an agent was used. */
export function streakOf(reply: Answers | null): Answered<"streak"> | null {
  return reply?.answers.find((answer): answer is Answered<"streak"> => answer.found.kind === "streak") ?? null;
}

/** How the awards stand. */
export function awardsOf(reply: Answers | null): Answered<"awards"> | null {
  return reply?.answers.find((answer): answer is Answered<"awards"> => answer.found.kind === "awards") ?? null;
}

/** What was used inside each window asked about. */
export function windowsOf(reply: UsageReply | null): Answered<"window">[] {
  return (reply?.answers ?? []).filter((answer): answer is Answered<"window"> => answer.found.kind === "window");
}

/** The groups of all that was used, not of what one group did. */
export function groupsOf(reply: Answers | null, by: UsageGrouping): Answered<"groups"> | null {
  const isIt = (answer: UsageAnswer): answer is Answered<"groups"> =>
    answer.found.kind === "groups" && answer.question.kind === "groups" && answer.question.by === by && answer.question.within === null;
  return reply?.answers.find(isIt) ?? null;
}

/** The groups of Breakdown's table: the only ones compared. */
export function tableOf(reply: UsageReply | null): Answered<"groups"> | null {
  const isIt = (answer: UsageAnswer): answer is Answered<"groups"> =>
    answer.found.kind === "groups" && answer.question.kind === "groups" && answer.question.compare;
  return reply?.answers.find(isIt) ?? null;
}

/** The sessions of the group opened in it. */
export function openedOf(reply: UsageReply | null): Answered<"groups"> | null {
  const isIt = (answer: UsageAnswer): answer is Answered<"groups"> =>
    answer.found.kind === "groups" && answer.question.kind === "groups" && answer.question.within !== null;
  return reply?.answers.find(isIt) ?? null;
}

/** A tab whose figures are the core's answers. */
export type FiguresTab = Exclude<StatsTab, "limits">;

/** The workspaces to choose from. */
export function menuOf(reply: UsageReply | null): Answered<"menu"> | null {
  return reply?.answers.find((answer): answer is Answered<"menu"> => answer.found.kind === "menu") ?? null;
}
