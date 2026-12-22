import { describe, expect, it } from "vitest";
import type { UsageComparison } from "../../ipc/generated/usage/UsageComparison";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import { answerOf, groupOf, groupsFound, LAST_WEEK, modelGroup, sumOf, THIS_WEEK } from "./usageReply.testSupport";
import { leadingSentences, sessionsSentence, spentSentence, weekCompared, weekDays } from "./weekWords";

const PRICED = sumOf({ input: 100, output: 46_300_000 }, { costs: { input: 80 }, sessions: 3 });

function totals(sum: UsageSum, { measure = "spend" as UsageMeasure, comparison = { kind: "nothingBefore" } as UsageComparison, week = LAST_WEEK } = {}) {
  const question = { kind: "totals", span: { kind: "week", of: week.week.monday }, scope: null, measure, compare: true } as const;
  const found = { kind: "totals", sum, comparison } as const;
  return { ...answerOf(question, found, week), question, found };
}

function models(groups: UsageGroup[], measure: UsageMeasure = "spend") {
  const question = { kind: "groups", by: "model", within: null, span: { kind: "week", of: null }, scope: null, measure, list: { kind: "top", n: 1 }, compare: false } as const;
  const found = groupsFound(groups);
  return { ...answerOf(question, found), question, found };
}

describe("a week against the one before", () => {
  const caption = (kind: Exclude<UsageComparison["kind"], "changed">, week = LAST_WEEK) => {
    const { change, caption } = weekCompared(totals(PRICED, { comparison: { kind }, week }));
    expect(change, `${kind} has no arrow`).toBeNull();
    return caption;
  };

  it("is set against a whole week once it is over, and against the same point while it runs", () => {
    const comparison = { kind: "changed", by: -0.2 } as const;
    expect(weekCompared(totals(PRICED, { comparison }))).toEqual({ change: { text: "↓ 20%", tone: "good" }, caption: "vs the week before" });
    expect(weekCompared(totals(PRICED, { comparison, week: THIS_WEEK })).caption, "asked for by its date").toBe("vs last week at this point");
  });

  it("says by its reason why it is not compared", () => {
    expect([caption("noUsage"), caption("noUsage", THIS_WEEK)]).toEqual(["no usage that week", "no usage this week"]);
    expect(caption("ledgerTooYoung")).toBe("no full week before to compare with");
    expect([caption("nothingBefore"), caption("tooMuchUnpriced")]).toEqual(["no comparable week before", "no comparable week before"]);
  });
});

describe("what a week cost, in a sentence", () => {
  it("says the change only when there is one", () => {
    expect(spentSentence(totals(PRICED, { comparison: { kind: "changed", by: -0.2 } }))).toBe("≈$80.00 spent (↓ 20% vs the week before).");
    expect(spentSentence(totals(PRICED))).toBe("≈$80.00 spent.");
  });

  it("says in words what the dialog marks with a \"+\", and never that unpriced usage was free", () => {
    const some = sumOf({ input: 100, output: 50 }, { costs: { input: 80 }, unpriced: { output: 50 } });
    expect(spentSentence(totals(some))).toBe("≈$80.00 spent, plus usage on models without a known price.");
    expect(spentSentence(totals(sumOf({ input: 50 })))).toBe("Usage on models without a known price only.");
  });
});

describe("the model that led a week", () => {
  const leading = (over: Partial<UsageGroup>) => ({ ...modelGroup(["anthropic", "opus"], PRICED, "Claude Opus 5.6"), share: 0.37, ...over });

  it("is named with its share, and the output as the week's, not as its own", () => {
    const [week, groups] = [totals(PRICED), [leading({}), leading({ share: 0.3 })]];
    expect(leadingSentences(week, models(groups))).toBe("Claude Opus 5.6 ran 37% of the spend. The week's output was 46.3M tokens, reasoning included.");
    expect(leadingSentences(week, models(groups, "tokens"))).toMatch(/^Claude Opus 5\.6 ran 37% of the tokens\. The week's output was/);
  });

  it("is not told of without an amount, without a name, or where nothing was used", () => {
    const unknown = groupOf({ kind: "unknownModel", agent: "claude" }, PRICED, { share: 0.9 });
    for (const groups of [[], [leading({ share: null })], [leading({ share: 0 })], [unknown, leading({})]]) {
      expect(leadingSentences(totals(PRICED), models(groups))).toBeNull();
    }
  });
});

describe("the sessions of a week", () => {
  it("are counted, with the day that had the most where one is known", () => {
    const busiest = { day: "2026-12-15", sum: sumOf({ input: 1_500 }, { costs: { input: 4 } }) };
    expect(sessionsSentence(totals(PRICED))).toBe("3 sessions with usage.");
    expect(sessionsSentence(totals(PRICED), busiest)).toBe("3 sessions with usage; the costliest day was Tue, Dec 15, 2026 (≈$4.00).");
    expect(sessionsSentence(totals(sumOf({ input: 1 }), { measure: "tokens" }), busiest)).toBe("1 session with usage; the busiest day was Tue, Dec 15, 2026 (1.5k).");
  });
});

describe("the days of a week", () => {
  it("are its first and its last by the calendar alone", () => {
    expect([weekDays("2026-11-02", "2026-11-08"), weekDays("2026-12-28", "2027-01-03")]).toEqual(["Nov 2 – Nov 8", "Dec 28 – Jan 3"]);
  });
});
