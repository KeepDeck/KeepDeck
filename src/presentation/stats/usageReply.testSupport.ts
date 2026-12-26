import type { TokenClasses } from "../../ipc/generated/usage/TokenClasses";
import type { UsageAwards } from "../../ipc/generated/usage/UsageAwards";
import type { UsageAnswer } from "../../ipc/generated/usage/UsageAnswer";
import type { UsageComparison } from "../../ipc/generated/usage/UsageComparison";
import type { UsageFound } from "../../ipc/generated/usage/UsageFound";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageGroupOf } from "../../ipc/generated/usage/UsageGroupOf";
import type { UsageGrouping } from "../../ipc/generated/usage/UsageGrouping";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";
import type { UsagePeriod } from "../../ipc/generated/usage/UsagePeriod";
import type { UsageQuestion } from "../../ipc/generated/usage/UsageQuestion";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { UsageRest } from "../../ipc/generated/usage/UsageRest";
import type { UsageRhythm } from "../../ipc/generated/usage/UsageRhythm";
import type { UsageStep } from "../../ipc/generated/usage/UsageStep";
import type { UsageStepLength } from "../../ipc/generated/usage/UsageStepLength";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import type { UsageWindow } from "../../ipc/generated/usage/UsageWindow";
import type { UsedWorkspace } from "../../ipc/generated/usage/UsedWorkspace";
import { awardsTold } from "./awards.testSupport";
import { localDayFromOrdinal, localDayName } from "./calendar";
import { CALENDAR_WEEKS, tabQuestions, type Answered, type FiguresTab, type Picked } from "./usageQuestions";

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
  over: { costs?: ByClass; unpriced?: ByClass; sessions?: number } = {},
): UsageSum {
  const { costs, unpriced = costs ? {} : tokens, sessions = 1 } = over;
  const of = (name: keyof ByClass) => part(tokens[name] ?? 0, costs?.[name] ?? 0, unpriced[name] ?? 0);
  const total = (of: ByClass = {}) => (of.input ?? 0) + (of.output ?? 0) + (of.cacheWrites ?? 0) + (of.cacheReads ?? 0);
  const all = part(total(tokens), total(costs), total(unpriced));
  const given = (of: ByClass = {}) => total({ ...of, output: 0 });
  return {
    wholeInput: part(given(tokens), given(costs), given(unpriced)),
    classes: { input: of("input"), output: of("output"), cacheWrites: of("cacheWrites"), cacheReads: of("cacheReads") },
    tokens: all.tokens - (tokens.cacheReads ?? 0),
    all,
    savedUsd: all.costUsd === null ? null : 0,
    sessions,
  };
}

/** An answer over the seven days to 22 Dec 2026, with usage in them. */
export function answerOf(question: UsageQuestion, found: UsageFound, over: Partial<UsageAnswer> = {}): UsageAnswer {
  return { question, week: null, first: "2026-12-16", last: "2026-12-22", used: true, found, ...over };
}

/** This week, on its Tuesday, as an answer about it tells it. */
export const THIS_WEEK = { first: "2026-12-21", last: "2026-12-22", week: { monday: "2026-12-21", over: false, before: "2026-12-14", after: null } };
/** The week before. */
export const LAST_WEEK = { first: "2026-12-14", last: "2026-12-20", week: { monday: "2026-12-14", over: true, before: "2026-12-07", after: null } };

export function replyOf(answers: UsageAnswer[], over: Partial<UsageReply> = {}): UsageReply {
  return { rev: 1, now: Date.UTC(2026, 11, 22, 12), holdsUntil: Date.UTC(2026, 11, 23), ledgerSince: "2026-02-02", heldBack: 0, answers, ...over };
}

/** A workspace of the ledger by its name, which is its id too. */
export function workspaceOf(name: string, over: Partial<UsedWorkspace> = {}): UsedWorkspace {
  return { identity: { kind: "token", id: name }, name, folder: `/work/${name}`, first: "2026-12-01", last: "2026-12-22", ...over };
}

/** The menu of the last seven days: each workspace with what it used, in the
 * order given. */
export function menuAnswer(lines: [UsedWorkspace, UsageSum][], measure: UsageMeasure = "tokens", span: UsagePeriod = { kind: "last", days: 7 }): Answered<"menu"> {
  const amount = (sum: UsageSum) => (measure === "spend" ? sum.all.costUsd : sum.tokens);
  const total = (of: (sum: UsageSum) => number) => lines.reduce((held, [, sum]) => held + of(sum), 0);
  const sum = sumOf(
    { input: total((sum) => sum.tokens), cacheReads: total((sum) => sum.classes.cacheReads.tokens) },
    { costs: { input: total((sum) => sum.all.costUsd ?? 0) }, unpriced: { input: total((sum) => sum.all.unpriced) } },
  );
  const whole = amount(sum) ?? 0;
  const workspaces = lines.map(([workspace, sum]) => {
    const part = amount(sum);
    return { workspace, sum, share: part === null || whole === 0 ? null : part / whole };
  });
  const [question, found] = [{ kind: "menu", span, measure }, { kind: "menu", workspaces, sum }] as const;
  return { ...answerOf(question, found), question, found };
}

/** A group used last at noon of 22 Dec. */
export function groupOf(of: UsageGroupOf, sum: UsageSum, over: Partial<UsageGroup> = {}): UsageGroup {
  return { of, sum, share: null, comparison: null, agents: [], lastAt: Date.UTC(2026, 11, 22, 12), ...over };
}

/** What a question for groups found, all of them. */
export function groupsFound(groups: UsageGroup[], over: Partial<Answered<"groups">["found"]> = {}): Answered<"groups">["found"] {
  return { kind: "groups", groups, rest: null, comparable: true, ...over };
}

export function workspaceGroup(workspace: UsedWorkspace, sum: UsageSum): UsageGroup {
  return groupOf({ kind: "workspace", ...workspace }, sum);
}

export function agentGroup(agent: string, sum: UsageSum): UsageGroup {
  return groupOf({ kind: "agent", agent }, sum);
}

/** A recorded team of workspace A by its name, which is its id too. */
export function teamGroup(name: string, sum: UsageSum, over: Partial<Extract<UsageGroupOf, { kind: "team" }>> = {}): UsageGroup {
  const workspace = workspaceOf("A");
  const { first, last } = workspace;
  return groupOf({ kind: "team", workspace, team: { kind: "recorded", id: name }, name, first, last, provenance: "recorded", ...over }, sum);
}

/** A session of claude in workspace A, without a name. */
export function sessionGroup(id: string, sum: UsageSum, over: Partial<Extract<UsageGroupOf, { kind: "session" }>> = {}): UsageGroup {
  const { identity: workspace, name: workspaceName } = workspaceOf("A");
  return groupOf({ kind: "session", agent: "claude", id, workspace, workspaceName, name: null, ...over }, sum);
}

/** A model by who served it and its id. */
export function modelGroup([provider, id]: [string | null, string], sum: UsageSum, name = id, agent = "claude"): UsageGroup {
  return groupOf({ kind: "model", identity: { provider, id }, name, agent }, sum);
}

/** What the reader set, where a case names nothing else. */
export function pickedOf(over: Partial<Picked> = {}): Picked {
  return { period: 7, workspace: null, measure: "tokens", dimension: "workspace", opened: null, week: null, ...over };
}

interface Told extends Partial<Picked> {
  sum?: UsageSum;
  /** That of all of it is the same, unless it is given. */
  comparison?: UsageComparison;
  comparisonOfAll?: UsageComparison;
  groups?: Partial<Record<UsageGrouping, UsageGroup[]>>;
  /** The groups' answers, but for the groups. */
  found?: Partial<Answered<"groups">["found"]>;
  rest?: Partial<Record<UsageGrouping, UsageRest>>;
  steps?: UsageStep[];
  rhythm?: Partial<UsageRhythm>;
  /** The sessions of the opened group. */
  sessions?: UsageGroup[];
  /** The workspaces of the menu, beside those that are groups. */
  workspaces?: UsedWorkspace[];
  /** Null while it is not known what was won. */
  awards?: UsageAwards | null;
  answer?: Partial<UsageAnswer>;
  reply?: Partial<UsageReply>;
}

/** Everything a tab asks for, answered as given. */
function replyTo(tab: FiguresTab, told: Told): UsageReply {
  const { sum = sumOf({ input: 1_000 }), comparison = { kind: "nothingBefore" }, comparisonOfAll = comparison, groups = {}, found = {}, rest = {}, steps = [], rhythm = {} } = told;
  const { sessions = [], workspaces = [], awards = awardsTold(), answer, reply, ...picked } = told;
  const { period, workspace, measure, dimension, opened, week } = pickedOf(picked);
  const answers = (question: UsageQuestion): UsageFound => {
    switch (question.kind) {
      case "totals":
        return { kind: "totals", sum, ...(question.compare ? { comparison, comparisonOfAll } : { comparison: null, comparisonOfAll: null }) };
      case "groups":
        if (question.within !== null) return groupsFound(sessions);
        return groupsFound(groups[question.by] ?? [], { rest: rest[question.by] ?? null, ...found });
      case "timeline":
        return { kind: "timeline", steps };
      case "menu":
        return { kind: "menu", workspaces: menuLines([...(groups.workspace ?? []), ...workspaces.map((of) => workspaceGroup(of, sum))]), sum };
      case "rhythm":
        return { kind: "rhythm", weekdays: times(7), hours: times(24), busiest: null, ...rhythm };
      case "awards":
        return { kind: "awards", awards };
      case "streak":
      case "window":
        throw new Error(`${tab} asks for no ${question.kind}`);
    }
  };
  const questions = tabQuestions(tab, { period, workspace, measure, dimension, opened, week });
  return replyOf(questions.map((question) => answerOf(question, answers(question), answer)), reply);
}

export const overviewReply = (told: Told = {}): UsageReply => replyTo("overview", told);
export const breakdownReply = (told: Told = {}): UsageReply => replyTo("breakdown", told);
export const achievementsReply = (told: Told = {}): UsageReply => replyTo("achievements", told);

/** The report of this week, or of the one `answer` is about, which is asked
 * for by its Monday once it is over. Its calendar runs up to today whichever
 * it is. */
export function weeklyReply(told: Told = {}): UsageReply {
  const about = { ...THIS_WEEK, ...told.answer };
  const week = about.week?.over ? Date.parse(about.week.monday) / 86_400_000 : null;
  const reply = replyTo("weekly", { week, steps: calendarSteps(), ...told, answer: about });
  const answers = reply.answers.map((answer) => (answer.found.kind === "timeline" ? { ...answer, week: null, first: CALENDAR_FIRST, last: THIS_WEEK.last } : answer));
  return { ...reply, answers };
}

/** The Monday Weekly's calendar begins with. */
const CALENDAR_FIRST = "2026-08-24";

/** The days of Weekly's calendar, with what was used on some of them. */
export function calendarSteps(used: Record<string, UsageSum> = {}): UsageStep[] {
  const first = Date.parse(CALENDAR_FIRST) / 86_400_000;
  // Of the last week, Monday and Tuesday are there.
  return Array.from({ length: (CALENDAR_WEEKS - 1) * 7 + 2 }, (_, index) => {
    const date = localDayFromOrdinal(first + index);
    const day = date === null ? "" : localDayName(date);
    return { day, hour: null, sum: used[day] ?? sumOf({}), agents: [] };
  });
}

/** So many days or hours without usage, but for those of `used`. */
export function times(count: number, used: Record<number, UsageSum> = {}): UsageSum[] {
  return Array.from({ length: count }, (_, index) => used[index] ?? sumOf({}));
}

/** What one agent used inside a window, day by day or hour by hour: from, to,
 * the tokens and the cache reads of each. */
export function windowAnswer(window: UsageWindow, steps: [from: number, to: number, tokens: number, cacheReads: number][], step: UsageStepLength = "day"): Answered<"window"> {
  const question = { kind: "window", ...window } as const;
  const found = { kind: "window", step, steps: steps.map(([from, to, tokens, cacheReads]) => ({ from, to, tokens, cacheReads })) } as const;
  return { ...answerOf(question, found), question, found: { ...found, steps: [...found.steps] } };
}

const menuLines = (groups: UsageGroup[]) =>
  groups.flatMap(({ of, sum, share }) => {
    if (of.kind !== "workspace") return [];
    const { kind: _, ...workspace } = of;
    return [{ workspace, sum, share }];
  });
