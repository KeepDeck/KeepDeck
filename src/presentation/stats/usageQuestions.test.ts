import { describe, expect, it } from "vitest";
import type { StatsTab } from "../../domain/usage/statsTabs";
import type { WorkspaceIdentity } from "../../domain/usage/workspaceIdentity";
import type { StatsPeriod } from "../../domain/usage/stats/period";
import { groupsOf, menuOf, shortList, tabQuestions, timelineOf, totalsOf } from "./usageQuestions";
import { agentGroup, answerOf, groupsFound, menuAnswer, overviewReply, replyOf, sumOf } from "./usageReply.testSupport";

const ASKED: WorkspaceIdentity = { kind: "token", id: "ws-a" };
const asked = (tab: StatsTab, period: StatsPeriod = 7, workspace: WorkspaceIdentity | null = null) => tabQuestions(tab, { period, workspace, measure: "spend" });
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

  it("is the menu alone where only that narrows, and nothing on a tab that never does", () => {
    expect(asked("breakdown").map((question) => question.kind)).toEqual(["menu"]);
    for (const tab of ["limits", "weekly", "achievements"] as const) expect(asked(tab)).toEqual([]);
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
    const breakdown = replyOf([menuAnswer([])]);
    expect([totalsOf(breakdown), timelineOf(breakdown), groupsOf(breakdown, "agent"), totalsOf(null)]).toEqual([null, null, null, null]);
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
