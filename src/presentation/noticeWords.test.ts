import { describe, expect, it } from "vitest";
import type { LimitNotice } from "../ipc/generated/limits/LimitNotice";
import { DAY, HOUR, LIMITS_NOW as NOW, MINUTE } from "./usage/limits.testSupport";
import type { UsageGroup } from "../ipc/generated/usage/UsageGroup";
import type { UsageSum } from "../ipc/generated/usage/UsageSum";
import { digestNoticeWords, limitNoticeWords } from "./noticeWords";
import { answerOf, groupOf, groupsFound, LAST_WEEK, modelGroup, sumOf } from "./stats/usageReply.testSupport";

const words = (over: Partial<LimitNotice> = {}) =>
  limitNoticeWords({ agent: "codex", windowMinutes: 10_080, outAt: NOW + 40 * MINUTE, resetsAt: NOW + 2 * DAY, judgedAt: NOW, ...over });

describe("limitNoticeWords", () => {
  it("says which limit runs out, in how long, and when it resets, counted from when it was judged", () => {
    expect(words()).toMatchObject({ title: "codex week window hits the limit in ~40m", body: "resets in 2d 0h" });
    expect(words({ judgedAt: NOW + 10 * MINUTE, resetsAt: NOW + HOUR })).toMatchObject({
      title: "codex week window hits the limit in ~30m", body: "resets in 50m",
    });
  });

  it("says that a limit is reached, and a plan's allowance as such", () => {
    expect(words({ outAt: NOW, windowMinutes: null, resetsAt: null })).toMatchObject({
      title: "codex plan window limit reached", body: "plan allowance",
    });
  });

  it("lets a later notice of the same window take the place of the one before, and of no other", () => {
    expect(words({ outAt: NOW + MINUTE }).tag).toBe(words().tag);
    const others = [{ agent: "claude" }, { windowMinutes: 300 }, { scope: "opus" }, { meter: "primary" }, { ordinal: 1 }];
    expect(new Set([words(), ...others.map(words)].map((said) => said.tag)).size).toBe(others.length + 1);
  });
});

describe("digestNoticeWords", () => {
  const PRICED = sumOf({ input: 100, output: 46_300_000 }, { costs: { input: 80 }, sessions: 3 });
  const LED = "Claude Opus 5.6 ran 37% of the spend. The week's output was 46.3M tokens, reasoning included.";
  const opus = { ...modelGroup(["anthropic", "opus"], PRICED, "Claude Opus 5.6"), share: 0.37 };
  function body(sum: UsageSum, groups: UsageGroup[], incomplete = false) {
    const of = { span: { kind: "week", of: "2026-12-14" }, scope: null, measure: "spend" } as const;
    const totals = answerOf({ kind: "totals", ...of, compare: true }, { kind: "totals", sum, comparison: { kind: "changed", by: -0.2 }, comparisonOfAll: null }, LAST_WEEK);
    const models = answerOf({ kind: "groups", by: "model", within: null, ...of, list: { kind: "top", n: 1 }, compare: false }, groupsFound(groups), LAST_WEEK);
    return digestNoticeWords({ week: "2026-12-14", totals, models, incomplete })?.body;
  }

  it("tells the money with its change, then the model that led and the output", () => {
    expect(body(PRICED, [opus])).toBe(`≈$80.00 spent (↓ 20% vs the week before). ${LED}`);
  });

  it("tells the sessions where no known model led", () => {
    const unknown = groupOf({ kind: "unknownModel", agent: "claude" }, PRICED, { share: 0.37 });
    expect(body(PRICED, [unknown])).toBe("≈$80.00 spent (↓ 20% vs the week before). 3 sessions with usage.");
    const unpriced = sumOf({ input: 50 }, { sessions: 1 });
    expect(body(unpriced, [{ ...opus, share: null }])).toBe("Usage on models without a known price only. 1 session with usage.");
  });

  it("says in one sentence more that some usage is missing", () => {
    expect(body(PRICED, [opus], true)).toMatch(/reasoning included\. Some usage could not be counted yet\.$/);
  });
});
