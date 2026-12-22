import type { StatsPeriod } from "../../domain/usage/stats/period";
import type { WorkspaceIdentity } from "../../domain/usage/workspaceIdentity";
import type { TokenClasses } from "../../ipc/generated/usage/TokenClasses";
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
import type { UsageStep } from "../../ipc/generated/usage/UsageStep";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import type { UsedWorkspace } from "../../ipc/generated/usage/UsedWorkspace";
import { tabQuestions, type Answered } from "./usageQuestions";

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
  return { ...answerOf({ kind: "menu", span, measure }, { kind: "menu", workspaces, sum }), found: { kind: "menu", workspaces, sum } };
}

/** A group used last at noon of 22 Dec. */
export function groupOf(of: UsageGroupOf, sum: UsageSum, over: Partial<UsageGroup> = {}): UsageGroup {
  return { of, sum, share: null, comparison: null, agents: [], lastAt: Date.UTC(2026, 11, 22, 12), ...over };
}

/** What a question for groups found, all of them. */
export function groupsFound(groups: UsageGroup[], over: Partial<Answered<"groups">["found"]> = {}): Answered<"groups">["found"] {
  return { kind: "groups", groups, rest: null, comparable: true, perModelSince: null, ...over };
}

export function workspaceGroup(workspace: UsedWorkspace, sum: UsageSum): UsageGroup {
  return groupOf({ kind: "workspace", ...workspace }, sum);
}

export function agentGroup(agent: string, sum: UsageSum): UsageGroup {
  return groupOf({ kind: "agent", agent }, sum);
}

/** A model by who served it and its id. */
export function modelGroup([provider, id]: [string | null, string], sum: UsageSum, name = id, agent = "claude"): UsageGroup {
  return groupOf({ kind: "model", identity: { provider, id }, name, agent }, sum);
}

/** Everything Overview asks for, answered: `sum` in all, and its groups and
 * steps as given. */
export function overviewReply({
  period = 7,
  workspace = null,
  measure = "tokens",
  sum = sumOf({ input: 1_000 }),
  comparison = { kind: "nothingBefore" },
  groups = {},
  rest = {},
  steps = [],
  answer = {},
  reply = {},
}: {
  period?: StatsPeriod;
  workspace?: WorkspaceIdentity | null;
  measure?: UsageMeasure;
  sum?: UsageSum;
  comparison?: UsageComparison;
  groups?: Partial<Record<UsageGrouping, UsageGroup[]>>;
  rest?: Partial<Record<UsageGrouping, UsageRest>>;
  steps?: UsageStep[];
  answer?: Partial<UsageAnswer>;
  reply?: Partial<UsageReply>;
} = {}): UsageReply {
  const found = (question: UsageQuestion): UsageFound => {
    switch (question.kind) {
      case "totals":
        return { kind: "totals", sum, comparison };
      case "groups":
        return groupsFound(groups[question.by] ?? [], { rest: rest[question.by] ?? null });
      case "timeline":
        return { kind: "timeline", steps };
      case "menu":
        return { kind: "menu", workspaces: menuLines(groups.workspace ?? []), sum };
      case "rhythm":
        throw new Error("Overview asks for no rhythm");
    }
  };
  return replyOf(tabQuestions("overview", { period, workspace, measure }).map((question) => answerOf(question, found(question), answer)), reply);
}

const menuLines = (groups: UsageGroup[]) =>
  groups.flatMap(({ of, sum, share }) => {
    if (of.kind !== "workspace") return [];
    const { kind: _, ...workspace } = of;
    return [{ workspace, sum, share }];
  });
