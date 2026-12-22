import { describe, expect, it } from "vitest";
import type { StatsTab } from "../../domain/usage/statsTabs";
import type { WorkspaceIdentity } from "../../domain/usage/workspaceIdentity";
import type { StatsPeriod } from "../../domain/usage/stats/period";
import { awardsOf, groupsOf, menuOf, openedOf, rhythmOf, shortList, streakOf, tableOf, tabQuestions, timelineOf, totalsOf } from "./usageQuestions";
import { achievementsReply, agentGroup, answerOf, breakdownReply, groupsFound, overviewReply, pickedOf, replyOf, sumOf, weeklyReply } from "./usageReply.testSupport";

const ASKED: WorkspaceIdentity = { kind: "token", id: "ws-a" };
const asked = (tab: StatsTab, period: StatsPeriod = 7, workspace: WorkspaceIdentity | null = null) => tabQuestions(tab, pickedOf({ period, workspace, measure: "spend" }));
const groupings = (workspace: WorkspaceIdentity | null) =>
  asked("overview", 7, workspace).flatMap((question) => (question.kind === "groups" ? [[question.by, question.list]] : []));

describe("what a tab asks for", () => {
  it("names each grouping once, with a workspace picked and without", () => {
    expect(groupings(null)).toEqual([["workspace", { kind: "top", n: 3 }], ["agent", { kind: "every" }], ["model", { kind: "top", n: 3 }]]);
    expect(groupings(ASKED)).toEqual([["agent", { kind: "everyAndTop", n: 3 }], ["model", { kind: "top", n: 3 }]]);
  });

  it("is of the picked period, workspace and measure alike", () => {
    const questions = asked("overview", 30, ASKED);
    expect(questions.map((question) => question.kind)).toEqual(["totals", "groups", "groups", "timeline", "menu"]);
    for (const question of questions) {
      expect(question).toMatchObject({ span: { kind: "last", days: 30 }, measure: "spend" });
      if (question.kind !== "menu") expect(question).toMatchObject({ scope: ASKED });
    }
    expect(questions[0]).toMatchObject({ compare: true });
  });

  it("steps by the hour through today alone", () => {
    const step = (period: StatsPeriod) => asked("overview", period).flatMap((question) => (question.kind === "timeline" ? [question.step] : []));
    expect([step(1), step(7), step("all")]).toEqual([["hour"], ["day"], ["day"]]);
    expect(asked("overview", 1)[0]).toMatchObject({ span: { kind: "today" } });
    expect(asked("overview", "all")[0]).toMatchObject({ span: { kind: "all" } });
  });

  it("is nothing on Limits, which no answer fills, and on Achievements how the awards stand", () => {
    expect([asked("limits"), asked("achievements")]).toEqual([[], [{ kind: "awards" }]]);
  });
});

describe("what Breakdown asks for", () => {
  const groups = (over: Parameters<typeof pickedOf>[0]) =>
    tabQuestions("breakdown", pickedOf(over)).flatMap((question) => (question.kind === "groups" ? [question] : []));
  const team = { kind: "team", workspace: ASKED, team: { kind: "none" } } as const;

  it("is every group, compared, with the totals for the notes and the menu", () => {
    expect(tabQuestions("breakdown", pickedOf()).map((question) => question.kind)).toEqual(["totals", "groups", "menu"]);
    expect(groups({ dimension: "model", period: 30, measure: "spend", workspace: ASKED })).toEqual([
      { kind: "groups", by: "model", within: null, span: { kind: "last", days: 30 }, scope: ASKED, measure: "spend", list: { kind: "every" }, compare: true },
    ]);
  });

  it("is also the sessions of the opened group, over the same usage", () => {
    const [table, opened] = groups({ dimension: "team", opened: team, period: 30, workspace: ASKED });
    expect(opened).toEqual({ ...table, by: "session", within: team, compare: false });
    expect(groups({ dimension: "model", opened: { kind: "unknownModel" } })).toHaveLength(2);
  });

  it("leaves a group of another grouping shut, whatever it is called", () => {
    expect(groups({ dimension: "workspace", opened: { kind: "agent", agent: "claude" } })).toHaveLength(1);
    expect(groups({ dimension: "session", opened: team })).toHaveLength(1);
  });

  it("is told apart from its opened group's sessions", () => {
    const reply = breakdownReply({ dimension: "team", opened: team });
    expect([tableOf(reply)?.question.by, openedOf(reply)?.question.by]).toEqual(["team", "session"]);
    expect(openedOf(breakdownReply())).toBeNull();
  });
});

describe("what Weekly asks for", () => {
  const MONDAY = Date.UTC(2026, 11, 14) / 86_400_000;
  const weekly = (over: Parameters<typeof pickedOf>[0] = {}) => tabQuestions("weekly", pickedOf({ measure: "spend", ...over }));

  it("is one week and the calendar it sits in, and no menu", () => {
    const span = { kind: "week", of: "2026-12-14" };
    const groups = { kind: "groups", within: null, span, scope: null, measure: "spend", list: { kind: "top", n: 3 }, compare: false };
    expect(weekly({ week: MONDAY })).toEqual([
      { kind: "totals", span, scope: null, measure: "spend", compare: true },
      { ...groups, by: "model" },
      { ...groups, by: "team" },
      { kind: "rhythm", span, measure: "spend" },
      { kind: "timeline", step: "day", span: { kind: "weeks", count: 18 }, scope: null, measure: "spend" },
    ]);
  });

  it("is the week that runs, by no date, where none is picked or the link names none", () => {
    for (const week of [null, MONDAY + 0.5]) expect(weekly({ week })[0]).toMatchObject({ span: { kind: "week", of: null } });
  });

  it("is how the awards stand as well, for the week that runs alone", () => {
    const kinds = (week: number | null) => weekly({ week }).map(({ kind }) => kind);
    expect([kinds(null).includes("awards"), kinds(MONDAY).includes("awards")]).toEqual([true, false]);
  });

  it("is of every workspace and no period, whatever is picked for the other tabs", () => {
    expect(weekly({ workspace: ASKED, period: 30 })).toEqual(weekly());
  });

  it("has an answer of its own kind for the days and the hours", () => {
    expect([rhythmOf(weeklyReply())?.found.weekdays.length, rhythmOf(overviewReply())]).toEqual([7, null]);
  });
});

describe("an answer found by its question", () => {
  it("is found wherever it stands, and missing while the reply is another tab's", () => {
    const reply = overviewReply({ groups: { agent: [agentGroup("kimi", sumOf({ input: 1 }))] } });
    expect(totalsOf(reply)?.found.kind).toBe("totals");
    expect(timelineOf(reply)?.found.kind).toBe("timeline");
    expect(groupsOf(reply, "agent")?.found.groups).toHaveLength(1);
    expect(groupsOf(reply, "workspace")?.found.groups).toEqual([]);
    expect(menuOf(reply)?.found.workspaces).toEqual([]);
    const breakdown = breakdownReply({ dimension: "team" });
    expect([timelineOf(breakdown), groupsOf(breakdown, "agent"), totalsOf(null)]).toEqual([null, null, null]);
  });

  it("is found for the streak and the awards, each by its kind", () => {
    const streak = replyOf([answerOf({ kind: "streak" }, { kind: "streak", days: 4 })]);
    expect([streakOf(streak)?.found.days, streakOf(achievementsReply()), streakOf(null)]).toEqual([4, null, null]);
    expect([awardsOf(achievementsReply())?.found.kind, awardsOf(streak), awardsOf(null)]).toEqual(["awards", null, null]);
  });

  it("is told apart by what it was grouped by", () => {
    const question = { kind: "groups", by: "model", within: null, span: { kind: "all" }, scope: null, measure: "tokens", list: { kind: "every" }, compare: false } as const;
    const reply = replyOf([answerOf(question, groupsFound([]))]);
    expect(groupsOf(reply, "agent")).toBeNull();
    expect(groupsOf(reply, "model")).not.toBeNull();
    const opened = { ...question, within: { kind: "agent", agent: "kimi" } } as const;
    expect(groupsOf(replyOf([answerOf(opened, groupsFound([]))]), "model"), "it is of one agent only").toBeNull();
  });
});

describe("a short list", () => {
  const groups = ["a", "b", "c", "d", "e"].map((agent) => agentGroup(agent, sumOf({ input: 1 })));
  it("names those before the rest, and every one when there is none", () => {
    const of = (count: number, rest: number) =>
      shortList(groupsFound(groups.slice(0, count), { rest: rest === 0 ? null : { groups: rest, sum: sumOf({}), share: null } })).length;
    expect([of(5, 2), of(3, 2), of(4, 0), of(2, 0)]).toEqual([3, 3, 4, 2]);
  });
});
